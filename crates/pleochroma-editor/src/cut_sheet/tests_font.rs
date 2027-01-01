//! The font of the HTML sheet: the page carries the font it was measured with and names its
//! family first in every text style.

use super::{
    SheetDetails, SheetMaterials, cutting_sheet_document_with, tests::round_brilliant_design,
    web_font::font_faces,
};
use pleochroma_text::FAMILY;

/// The HTML of the round brilliant with `title`.
fn round_html(title: &str) -> String {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        title: title.to_string(),
        ..SheetDetails::default()
    };
    cutting_sheet_document_with(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve fits")
}

/// The page holds one font face per weight of the family as a `data:` URI, and every text
/// style (the page's own and the SVG views') names the family first, never `Helvetica` or
/// `Arial`.
#[test]
fn the_html_holds_the_font_face_and_names_the_family_in_every_text_style() {
    let html = round_html("Грань Ä1");
    assert_eq!(html.matches("@font-face").count(), 2, "one face per weight");
    assert_eq!(html.matches("data:font/ttf;base64,").count(), 2);
    assert!(html.contains("font-weight: 400;"));
    assert!(html.contains("font-weight: 700;"));
    assert!(!html.contains("Helvetica"));
    assert!(!html.contains("Arial"));
    let declarations = html.match_indices("font-family").count();
    // Two faces, the page's body style and the SVG of each of the four views.
    assert!(declarations >= 7, "{declarations} declarations");
    for (at, _) in html.match_indices("font-family") {
        let value = html[at + "font-family".len()..].trim_start_matches([':', '=', ' ', '"', '\'']);
        assert!(
            value.starts_with(FAMILY),
            "{}",
            &value[..value.len().min(40)]
        );
    }
}

/// The template's placeholders are filled in an order that a title cannot disturb: a title that
/// spells a placeholder stays a title and the font face stays in the style.
#[test]
fn a_title_that_spells_a_placeholder_stays_a_title() {
    let html = round_html("{FAMILY} {FONT_FACES} {TITLE} {VIEWS_CSS}");
    assert!(html.contains("<title>{FAMILY} {FONT_FACES} {TITLE} {VIEWS_CSS}</title>"));
    assert_eq!(html.matches("@font-face").count(), 2);
    assert!(
        html.contains(".views .cell {"),
        "the views rules are in the style"
    );
}

/// The face holds the glyphs of the characters of the page: more characters, a larger face,
/// and a page of ASCII text only still gets both weights.
#[test]
fn the_font_face_follows_the_characters_of_the_page() {
    let small = font_faces("abc").expect("the font opens");
    let large = font_faces("abc Грань Ä1").expect("the font opens");
    assert_eq!(small.matches("@font-face").count(), 2);
    assert_eq!(large.matches("@font-face").count(), 2);
    assert!(
        large.len() > small.len(),
        "{} against {}",
        large.len(),
        small.len()
    );
    assert!(small.contains(&format!("font-family: '{FAMILY}';")));
}

/// The bytes of the first font face of `css` (the base64 of its `data:` URI).
fn first_face(css: &str) -> Vec<u8> {
    let start = css.find("base64,").expect("a data URI") + "base64,".len();
    let encoded: String = css[start..]
        .chars()
        .take_while(|letter| *letter != ')')
        .collect();
    let value = |letter: char| match letter {
        'A'..='Z' => u32::from(letter) - u32::from('A'),
        'a'..='z' => u32::from(letter) - u32::from('a') + 26,
        '0'..='9' => u32::from(letter) - u32::from('0') + 52,
        '+' => 62,
        '/' => 63,
        other => panic!("{other:?} is not base64"),
    };
    let mut bytes = Vec::new();
    let letters: Vec<char> = encoded.chars().filter(|letter| *letter != '=').collect();
    for group in letters.chunks(4) {
        let bits = group
            .iter()
            .fold(0_u32, |bits, &letter| (bits << 6) | value(letter))
            << (6 * (4 - group.len()));
        let [_, first, second, third] = bits.to_be_bytes();
        let count = group.len() - 1;
        bytes.extend_from_slice(&[first, second, third][..count]);
    }
    bytes
}

fn be16(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]))
}

/// The table `tag` of the font file `font`.
fn table(font: &[u8], tag: [u8; 4]) -> Option<&[u8]> {
    (0..be16(font, 4)).find_map(|index| {
        let record = 12 + 16 * index;
        (font[record..record + 4] == tag).then(|| {
            let offset = be16(font, record + 8) << 16 | be16(font, record + 10);
            let length = be16(font, record + 12) << 16 | be16(font, record + 14);
            &font[offset..offset + length]
        })
    })
}

/// The glyph the `cmap` of `font` has for `letter` in a format 4 subtable (the characters of the
/// basic plane), `None` for a letter it has no glyph for.
fn glyph_of(font: &[u8], letter: char) -> Option<usize> {
    let cmap = table(font, *b"cmap").expect("a character map");
    let code = u32::from(letter);
    for record in 0..be16(cmap, 2) {
        let sub = &cmap[(be16(cmap, 8 + 8 * record) << 16 | be16(cmap, 10 + 8 * record))..];
        if be16(sub, 0) != 4 {
            continue;
        }
        let segments = be16(sub, 6) / 2;
        for segment in 0..segments {
            let end = be16(sub, 14 + 2 * segment);
            if code as usize > end {
                continue;
            }
            let start = be16(sub, 16 + 2 * segments + 2 * segment);
            if (code as usize) < start {
                return None;
            }
            let delta = be16(sub, 16 + 4 * segments + 2 * segment);
            let range_at = 16 + 6 * segments + 2 * segment;
            let range = be16(sub, range_at);
            let glyph = if range == 0 {
                code as usize
            } else {
                be16(sub, range_at + range + 2 * (code as usize - start))
            };
            return (glyph != 0).then_some((glyph + delta) & 0xFFFF);
        }
    }
    None
}

/// The face of a page whose only degree sign is the entity `&deg;` maps the degree sign to a
/// glyph, keeps the font's layout tables (the browser kerns as the sheet measured) and maps no
/// character the page does not show. Fails when the characters are read from the markup as
/// written, and when the layout tables are dropped from the face.
#[test]
fn the_face_maps_the_entity_and_keeps_the_layout_tables() {
    let css = font_faces("<td class=\"cheater\">+0.50&deg;&nbsp;AV</td>").expect("the font opens");
    let face = first_face(&css);
    assert_eq!(&face[..4], [0, 1, 0, 0], "TrueType outlines");
    assert!(glyph_of(&face, '\u{b0}').is_some(), "the degree sign");
    assert!(glyph_of(&face, '\u{a0}').is_some(), "the no-break space");
    assert!(glyph_of(&face, 'A').is_some() && glyph_of(&face, 'V').is_some());
    assert!(glyph_of(&face, 'Ä').is_none(), "a character the page lacks");
    assert!(
        glyph_of(&face, 'h').is_none(),
        "a letter that is only in a tag name"
    );
    for tag in [b"GPOS", b"GSUB", b"GDEF"] {
        assert!(
            table(&face, *tag).is_some_and(|data| !data.is_empty()),
            "{} is in the face",
            String::from_utf8_lossy(tag)
        );
    }
}
