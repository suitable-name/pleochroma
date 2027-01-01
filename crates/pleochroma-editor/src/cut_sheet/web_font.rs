//! The font of the HTML sheet: the glyphs the page uses, embedded as `@font-face` rules.
//!
//! The layout of the sheet is measured with `pleochroma-text`'s Noto Sans, so the page names that
//! family first in every text style and carries the font itself, as a subset in a `data:` URI of
//! the glyphs the page shows. The page is then drawn with the font it was measured with on every
//! machine, also without a network.

use super::{error::SheetError, html::base64_encode};
use pleochroma_text::{TextError, TextRenderer, Weight};
use std::{collections::BTreeSet, fmt::Write as _};

/// The size the characters are shaped at to find their glyphs; any size gives the same glyph.
const PROBE_SIZE: f32 = 16.0;

/// The `@font-face` rules for the characters `markup` shows: one rule per weight of the family,
/// each a subset of the glyphs of those characters carrying the font's layout tables and a
/// `kern` table, so the browser kerns and positions marks as the sheet's text was measured.
///
/// The characters are those of the text the page shows ([`shown_characters`]): character
/// references such as `&deg;` and `&nbsp;` count as the character they stand for, and the names
/// of tags and attributes do not count. A character the family has no glyph for gets no map
/// entry, so a browser falls back for it.
///
/// # Errors
///
/// [`SheetError::Font`] when the font cannot be opened or a subset cannot be cut: the page must
/// carry the font it was measured with, so it is not written without it.
pub(super) fn font_faces(markup: &str) -> Result<String, SheetError> {
    font_faces_with(TextRenderer::new(), markup)
}

/// The texts `markup` shows to a reader, in order: the text between tags, with character
/// references replaced by the characters they stand for and every control character (a line
/// break of the source) read as a space. A tag ends a text.
pub(super) fn shown_texts(markup: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let mut current = String::new();
    let mut rest = markup;
    while let Some(letter) = rest.chars().next() {
        match letter {
            '<' => {
                if !current.is_empty() {
                    texts.push(std::mem::take(&mut current));
                }
                rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
            }
            '&' => {
                let (shown, used) = character_reference(rest);
                current.push(shown);
                rest = &rest[used..];
            }
            _ => {
                current.push(if letter.is_control() { ' ' } else { letter });
                rest = &rest[letter.len_utf8()..];
            }
        }
    }
    if !current.is_empty() {
        texts.push(current);
    }
    texts
}

/// The characters of [`shown_texts`].
pub(super) fn shown_characters(markup: &str) -> BTreeSet<char> {
    shown_texts(markup)
        .iter()
        .flat_map(|text| text.chars())
        .collect()
}

/// The character the reference at the start of `text` (which starts with `&`) stands for and the
/// bytes it takes: `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`, `&nbsp;`, `&deg;` and the numeric
/// forms `&#39;` and `&#x27;`. Anything else is the `&` itself, one byte.
fn character_reference(text: &str) -> (char, usize) {
    let Some(end) = text.find(';').filter(|&end| end <= 10) else {
        return ('&', 1);
    };
    let name = &text[1..end];
    let shown = match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        "deg" => Some('\u{b0}'),
        _ => name.strip_prefix('#').and_then(|number| {
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }),
    };
    shown.map_or(('&', 1), |letter| (letter, end + 1))
}

/// [`font_faces`] with the result of opening the font given, so a test can hand in a failure.
fn font_faces_with(
    renderer: Result<TextRenderer, TextError>,
    markup: &str,
) -> Result<String, SheetError> {
    let mut renderer = renderer?;
    let characters = shown_characters(markup);
    let texts = shown_texts(markup);
    let mut css = String::new();
    for weight in Weight::ALL {
        let mut glyphs = Vec::new();
        let mut map = Vec::new();
        // The glyphs the browser ends up with when it shapes a text of the page: the font's
        // substitutions (a letter built from a base and a mark, a ligature) give glyphs that no
        // single character has, and a glyph left out of the face would be drawn empty.
        for text in &texts {
            glyphs.extend(
                renderer
                    .shape(text, weight, PROBE_SIZE)
                    .glyphs
                    .iter()
                    .map(|g| g.id),
            );
        }
        for &letter in &characters {
            let run = renderer.shape(&letter.to_string(), weight, PROBE_SIZE);
            if let [glyph] = run.glyphs.as_slice()
                && glyph.id != 0
            {
                glyphs.push(glyph.id);
                map.push((letter, glyph.id));
            }
        }
        let subset = renderer.subset(weight, &glyphs)?;
        let bytes = subset.web_face(&mut renderer, &map)?;
        let _ = writeln!(
            css,
            "  @font-face {{\n    font-family: '{}';\n    font-style: normal;\n    \
             font-weight: {};\n    src: url(data:font/ttf;base64,{}) format('truetype');\n  }}",
            pleochroma_text::FAMILY,
            weight.class(),
            base64_encode(&bytes)
        );
    }
    Ok(css)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font that cannot be opened or cut is an error that reaches the caller, not a page in
    /// the reader's own font. (The compiled-in fonts cannot be made to fail, so the failure is
    /// handed in at the seam [`font_faces_with`] and through the `From` mappings.)
    #[test]
    fn a_font_failure_is_an_error_and_not_a_page_without_the_font() {
        let failed = font_faces_with(Err(TextError::Font("damaged".to_string())), "abc");
        let Err(SheetError::Font(reason)) = &failed else {
            panic!("the failure must reach the caller: {failed:?}");
        };
        assert!(reason.contains("damaged"), "{reason}");
        let sentence = SheetError::from(TextError::Subset("no glyph".to_string())).to_string();
        assert!(sentence.contains("no glyph"), "{sentence}");
        assert!(font_faces_with(TextRenderer::new(), "abc").is_ok());
    }

    /// A character reference counts as the character it stands for and the names of tags and
    /// attributes do not count. Fails when the characters are read from the markup as written:
    /// the degree sign and the no-break space of an entity are then missing and the letters of
    /// `<td class>` are there.
    #[test]
    fn the_characters_of_a_page_are_those_it_shows() {
        let shown =
            shown_characters("<td class=\"cell\">41.00&deg;&nbsp;&#x42;&#67;&amp;&lt;&#39;</td>");
        for letter in ['\u{b0}', '\u{a0}', 'B', 'C', '&', '<', '\'', '4', '.', '0'] {
            assert!(shown.contains(&letter), "{letter:?} is shown");
        }
        for letter in ['d', 'l', 's', 'a', 'c', 'e'] {
            assert!(!shown.contains(&letter), "{letter:?} is only in a tag");
        }
        assert_eq!(
            shown_texts("<p>one</p>\n<p>two &amp; three</p>"),
            ["one", " ", "two & three"],
            "a tag ends a text, a line break reads as a space"
        );
    }

    /// A page whose only degree sign is the entity `&deg;` still gets the degree glyph in its
    /// font face: the face of that page is larger than the face of a page without it.
    #[test]
    fn a_degree_sign_written_as_an_entity_is_in_the_font_face() {
        let with = font_faces("<td>&deg;</td>").expect("the faces");
        let without = font_faces("<td></td>").expect("the faces");
        assert!(
            with.len() > without.len(),
            "{} against {}",
            with.len(),
            without.len()
        );
    }

    /// Every escape `html_escape` writes decodes back to the character it stands for, and the
    /// text of a tag, an attribute or a data URI is not read. Fails when the character
    /// references are not decoded or the markup itself is scanned.
    #[test]
    fn the_scanner_decodes_what_html_escape_writes() {
        for text in ["a&b", "<x>", "\"q\"", "it's", "é"] {
            let shown = shown_characters(&crate::cut_sheet::html::html_escape(text));
            let expected: BTreeSet<char> = text.chars().collect();
            assert_eq!(shown, expected, "{text}");
        }
        assert_eq!(
            shown_characters("<img src=\"data:image/png;base64,QUJD\">x"),
            BTreeSet::from(['x'])
        );
    }
}
