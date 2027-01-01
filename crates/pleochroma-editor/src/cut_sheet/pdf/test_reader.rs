//! The test reader of a PDF file and of its content streams: it finds an object by number,
//! decodes the `ToUnicode` map and the `W` widths, and reads every text object of a page back
//! into its glyphs and text, with `ActualText` taking precedence over the map.
//!
//! The streams of the sheet are uncompressed and its objects are written by `pdf-writer` in a
//! fixed layout ([`super::embed`]), so the reader finds an object by its number.

use super::embed::{FIRST_FONT_REF, FIRST_PAGE_REF, REFS_PER_FONT};
use std::collections::BTreeMap;

/// The text of every glyph id of each font, as a `ToUnicode` map or the typesetter gives it.
pub(in crate::cut_sheet) type Texts = [BTreeMap<u16, String>; 2];

/// One text of a page: a `BT` ... `ET` object of a content stream.
#[derive(Debug, Clone, Default)]
pub(in crate::cut_sheet) struct Op {
    /// The font: 0 Regular (`/F1`), 1 Bold (`/F2`).
    pub font: usize,
    /// The size in points.
    pub size: f32,
    /// Where the pen starts.
    pub x: f32,
    /// The baseline, PDF space (up).
    pub y: f32,
    /// The glyph ids written, in order.
    pub gids: Vec<u16>,
    /// The sum of the adjustments of the `TJ` array, thousandths of an em (positive moves left).
    pub adjust: f32,
    /// Each span's `ActualText` once, with unmarked glyphs read through `ToUnicode`.
    pub text: String,
}

/// The first position of `needle` in `hay` at or after `from`.
pub(in crate::cut_sheet) fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    hay.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| at + from)
}

/// How often `needle` occurs in `hay`.
pub(in crate::cut_sheet) fn count(hay: &[u8], needle: &[u8]) -> usize {
    hay.windows(needle.len())
        .filter(|window| *window == needle)
        .count()
}

/// Where the body of object `id` starts.
fn object_start(pdf: &[u8], id: i32) -> usize {
    let head = format!("\n{id} 0 obj\n");
    let Some(at) = find(pdf, head.as_bytes(), 0) else {
        panic!("object {id} is in the file");
    };
    at + head.len()
}

/// The dictionary text of object `id`: from its start to its stream or its end.
pub(in crate::cut_sheet) fn dict(pdf: &[u8], id: i32) -> String {
    let start = object_start(pdf, id);
    let end = [find(pdf, b"stream\n", start), find(pdf, b"endobj", start)]
        .into_iter()
        .flatten()
        .min()
        .expect("the object ends");
    String::from_utf8_lossy(&pdf[start..end]).into_owned()
}

/// The data of the stream of object `id`, as long as its `/Length` says.
pub(in crate::cut_sheet) fn stream_bytes(pdf: &[u8], id: i32) -> &[u8] {
    let head = dict(pdf, id);
    let length: usize = head
        .split("/Length ")
        .nth(1)
        .and_then(|rest| {
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .ok()
        })
        .expect("the stream states its length");
    let start = find(pdf, b"stream\n", object_start(pdf, id)).expect("a stream") + 7;
    &pdf[start..start + length]
}

/// The object number of the `k`-th object of font `font` (0 Type0, 1 CID font, 2 descriptor,
/// 3 font file, 4 `ToUnicode`).
pub(in crate::cut_sheet) const fn font_object(font: usize, k: i32) -> i32 {
    let font = if font == 0 { 0 } else { 1 };
    FIRST_FONT_REF + REFS_PER_FONT * font + k
}

/// The `ToUnicode` map of `font`: glyph id of the subset to its text.
pub(in crate::cut_sheet) fn cmap(pdf: &[u8], font: usize) -> BTreeMap<u16, String> {
    let text = String::from_utf8_lossy(stream_bytes(pdf, font_object(font, 4))).into_owned();
    let mut map = BTreeMap::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.ends_with("beginbfchar") {
            inside = true;
        } else if line == "endbfchar" {
            inside = false;
        } else if inside {
            let mut parts = line.split_whitespace();
            let (Some(glyph), Some(units)) = (parts.next(), parts.next()) else {
                continue;
            };
            let glyph = u16::from_str_radix(glyph.trim_matches(['<', '>']), 16).expect("an id");
            let units: Vec<u16> = units
                .trim_matches(['<', '>'])
                .as_bytes()
                .chunks(4)
                .map(|hex| {
                    u16::from_str_radix(std::str::from_utf8(hex).expect("hex"), 16).expect("hex")
                })
                .collect();
            map.insert(glyph, String::from_utf16(&units).expect("UTF-16"));
        }
    }
    map
}

/// The `W` array of `font`: width of each glyph id of the subset, thousandths of an em.
pub(in crate::cut_sheet) fn widths(pdf: &[u8], font: usize) -> BTreeMap<u16, f32> {
    let head = dict(pdf, font_object(font, 1));
    let at = head.find("/W [").expect("a W array") + 3;
    let mut body = String::new();
    let mut depth = 0;
    for letter in head[at..].chars() {
        match letter {
            '[' => {
                depth += 1;
                body.push_str(" [ ");
            }
            ']' => {
                depth -= 1;
                body.push_str(" ] ");
                if depth == 0 {
                    break;
                }
            }
            other => body.push(other),
        }
    }
    let (mut out, mut depth, mut start, mut next) = (BTreeMap::new(), 0, 0_u16, 0_u16);
    for token in body.split_whitespace() {
        match token {
            "[" => {
                depth += 1;
                if depth == 2 {
                    next = start;
                }
            }
            "]" => depth -= 1,
            _ if depth == 1 => start = token.parse().expect("a glyph id"),
            _ => {
                out.insert(next, token.parse().expect("a width"));
                next += 1;
            }
        }
    }
    out
}

/// Read each text object, keeping the visible glyphs even when a span supplies their text.
pub(in crate::cut_sheet) fn ops(content: &[u8], texts: &Texts) -> Vec<Op> {
    let mut out = Vec::new();
    let mut current: Option<Op> = None;
    let mut span = None;
    let mut rest = content.trim_ascii_start();
    while !rest.is_empty() {
        // The property dictionary can cover several lines. Consume its string as bytes so
        // parentheses, line breaks or operator names in the replacement stay inside it.
        if let Some(properties) = rest.strip_prefix(b"/Span") {
            let op = current.as_ref().expect("a span inside BT ... ET");
            assert!(span.is_none(), "the sheet does not nest spans");
            let (text, tail) = read_span(properties);
            span = Some((op.gids.len(), text));
            rest = tail.trim_ascii_start();
            continue;
        }
        let mut lines = rest.splitn(2, |&byte| byte == b'\n');
        let line = lines.next().expect("an operator").trim_ascii_end();
        rest = lines.next().unwrap_or_default().trim_ascii_start();
        match line {
            b"BT" => {
                assert!(current.is_none(), "nested BT");
                current = Some(Op::default());
            }
            b"ET" => {
                assert!(span.is_none(), "a span needs EMC before ET");
                out.push(current.take().expect("ET after BT"));
            }
            b"EMC" => {
                let op = current.as_mut().expect("EMC inside BT ... ET");
                let (start, text) = span.take().expect("EMC after BDC");
                assert!(op.gids.len() > start, "ActualText must cover glyphs");
                op.text.push_str(&text);
            }
            _ => {
                assert!(
                    !line.ends_with(b"BDC") && !line.starts_with(b"/ActualText"),
                    "unexpected marked content {line:?}"
                );
                if let Some(op) = current.as_mut() {
                    read_line(op, line, span.is_none().then_some(texts));
                }
            }
        }
    }
    assert!(current.is_none(), "missing ET");
    out
}

/// The inline property dictionary and BDC operator after the sheet's /Span tag.
fn read_span(properties: &[u8]) -> (String, &[u8]) {
    let value = properties
        .trim_ascii_start()
        .strip_prefix(b"<<")
        .expect("an inline property dictionary")
        .trim_ascii_start()
        .strip_prefix(b"/ActualText")
        .expect("an ActualText property")
        .trim_ascii_start();
    let (bytes, used) = pdf_string(value);
    let tail = value[used..]
        .trim_ascii_start()
        .strip_prefix(b">>")
        .expect("the property dictionary ends")
        .trim_ascii_start()
        .strip_prefix(b"BDC")
        .expect("BDC after the property dictionary");
    assert!(tail.first().is_some_and(u8::is_ascii_whitespace));
    let text = if bytes.starts_with(&[0xFE, 0xFF]) {
        let (pairs, remainder) = bytes[2..].as_chunks::<2>();
        assert!(remainder.is_empty(), "odd byte count in UTF-16BE");
        let units: Vec<_> = pairs.iter().copied().map(u16::from_be_bytes).collect();
        String::from_utf16(&units).expect("UTF-16BE ActualText")
    } else {
        assert!(bytes.is_ascii(), "non-ASCII ActualText needs a BOM");
        String::from_utf8(bytes).expect("ASCII ActualText")
    };
    (text, tail)
}

/// One line of a text object into `op`.
fn read_line(op: &mut Op, line: &[u8], unmarked: Option<&Texts>) {
    if let Some(array) = line.strip_suffix(b"TJ") {
        let inner = array
            .trim_ascii_end()
            .strip_prefix(b"[")
            .and_then(|items| items.strip_suffix(b"]"))
            .expect("a TJ array");
        let start = op.gids.len();
        read_array(op, inner);
        if let Some(texts) = unmarked {
            for glyph in &op.gids[start..] {
                if let Some(text) = texts[op.font].get(glyph) {
                    op.text.push_str(text);
                } else {
                    assert_eq!(*glyph, 0, "missing ToUnicode entry");
                }
            }
        }
        return;
    }
    let line = std::str::from_utf8(line).expect("an ASCII text operator");
    if let Some(rest) = line.strip_suffix(" Tf") {
        let mut parts = rest.split_whitespace();
        op.font = usize::from(parts.next() == Some("/F2"));
        op.size = parts
            .next()
            .and_then(|size| size.parse().ok())
            .expect("a size");
    } else if let Some(rest) = line.strip_suffix(" Td") {
        let mut parts = rest.split_whitespace();
        op.x = parts.next().and_then(|x| x.parse().ok()).expect("an x");
        op.y = parts.next().and_then(|y| y.parse().ok()).expect("a y");
    } else {
        assert!(line.ends_with(" Ts"), "unexpected text operator {line}");
    }
}

/// The glyph strings and adjustments of a `TJ` array.
fn read_array(op: &mut Op, inner: &[u8]) {
    let mut rest = inner.trim_ascii_start();
    while !rest.is_empty() {
        if matches!(rest[0], b'(' | b'<') {
            let (bytes, used) = pdf_string(rest);
            assert!(
                bytes.len() % 2 == 0,
                "glyph ids are two bytes each: {bytes:?}"
            );
            op.gids
                .extend(bytes.chunks(2).map(|id| u16::from_be_bytes([id[0], id[1]])));
            rest = rest[used..].trim_ascii_start();
        } else {
            let end = rest
                .iter()
                .position(|&byte| matches!(byte, b' ' | b'<' | b'('))
                .unwrap_or(rest.len());
            let number = std::str::from_utf8(&rest[..end]).expect("ASCII");
            op.adjust += number.parse::<f32>().expect("an adjustment");
            rest = rest[end..].trim_ascii_start();
        }
    }
}

/// The value of the PDF string that starts `src` (a literal `( ... )` or a hex `< ... >` string,
/// PDF 32000-1 7.3.4.2 and 7.3.4.3), and how many bytes of `src` it takes up.
fn pdf_string(src: &[u8]) -> (Vec<u8>, usize) {
    if src[0] == b'<' {
        hex_string(src)
    } else {
        assert_eq!(src[0], b'(', "a literal or hex PDF string");
        literal_string(src)
    }
}

/// A hex string: white space is ignored, a last odd digit counts as followed by 0.
fn hex_string(src: &[u8]) -> (Vec<u8>, usize) {
    let end = src
        .iter()
        .position(|&byte| byte == b'>')
        .expect("a closed string");
    let digits: Vec<u8> = src[1..end]
        .iter()
        .filter(|byte| !byte.is_ascii_whitespace())
        .map(|&byte| {
            u8::try_from(char::from(byte).to_digit(16).expect("a hex digit")).expect("a nibble")
        })
        .collect();
    let bytes = digits
        .chunks(2)
        .map(|pair| (pair[0] << 4) | pair.get(1).copied().unwrap_or(0))
        .collect();
    (bytes, end + 1)
}

/// A literal string: balanced parentheses, backslash escapes (`\n \r \t \b \f \( \) \\`, one to
/// three octal digits, a backslash before an end of line continues the line), and an end of line
/// inside the string reads as `\n`.
fn literal_string(src: &[u8]) -> (Vec<u8>, usize) {
    let (mut out, mut depth, mut at) = (Vec::new(), 1, 1);
    while depth > 0 {
        let byte = *src.get(at).expect("a closed string");
        at += 1;
        match byte {
            b'\\' => {
                let escaped = *src.get(at).expect("an escape");
                at += 1;
                match escaped {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'b' => out.push(0x08),
                    b'f' => out.push(0x0C),
                    b'0'..=b'7' => {
                        let mut value = u32::from(escaped - b'0');
                        for _ in 0..2 {
                            match src.get(at) {
                                Some(&digit @ b'0'..=b'7') => {
                                    value = value * 8 + u32::from(digit - b'0');
                                    at += 1;
                                }
                                _ => break,
                            }
                        }
                        out.push(u8::try_from(value & 0xFF).expect("a byte"));
                    }
                    b'\r' => {
                        if src.get(at) == Some(&b'\n') {
                            at += 1;
                        }
                    }
                    b'\n' => {}
                    other => out.push(other),
                }
            }
            b'(' => {
                depth += 1;
                out.push(byte);
            }
            b')' => {
                depth -= 1;
                if depth > 0 {
                    out.push(byte);
                }
            }
            b'\r' => {
                if src.get(at) == Some(&b'\n') {
                    at += 1;
                }
                out.push(b'\n');
            }
            other => out.push(other),
        }
    }
    (out, at)
}

/// The string reader decodes both string forms of PDF exactly.
#[test]
fn the_string_reader_decodes_literal_and_hex_strings() {
    // Escapes: \b, \f, \(, \), \\, octal with one to three digits, and a raw high byte.
    let (bytes, used) = pdf_string(b"(\\000\\002\\b\\f\\(\\)\\\\\\027\\7\xC3) rest");
    assert_eq!(bytes, [0, 2, 8, 12, b'(', b')', b'\\', 0o27, 7, 0xC3]);
    assert_eq!(used, 27);
    // \n \r \t, a three-digit octal that overflows a byte keeps its low eight bits, and a
    // digit after a three-digit escape stays a character.
    let (bytes, _) = pdf_string(b"(\\n\\r\\t\\4001)");
    assert_eq!(bytes, [b'\n', b'\r', b'\t', 0, b'1']);
    // Balanced unescaped parentheses belong to the string.
    let (bytes, used) = pdf_string(b"(a(b)c) 1");
    assert_eq!(bytes, b"a(b)c");
    assert_eq!(used, 7);
    // A line continuation vanishes, a raw end of line reads as \n.
    let (bytes, _) = pdf_string(b"(a\\\r\nb\r\nc)");
    assert_eq!(bytes, b"ab\nc");
    // Hex: white space ignored, an odd last digit padded with 0.
    let (bytes, used) = pdf_string(b"<00 0 2\n0A1> x");
    assert_eq!(bytes, [0x00, 0x02, 0x0A, 0x10]);
    assert_eq!(used, 12);
    // A whole array: strings of both forms and adjustments between them.
    let mut op = Op::default();
    read_array(&mut op, b"(\\000\\002\\b\\000) 40.5 <0102> -0.5(\\000\\f)");
    assert_eq!(op.gids, [2, 0x0800, 0x0102, 12]);
    assert!((op.adjust - 40.0).abs() < 1e-4);
}

/// Two arrays in one span share one replacement. Glyphs outside it still use the map.
#[test]
fn actual_text_replaces_only_the_marked_arrays_once() {
    let texts = [
        BTreeMap::from([(1, "A".to_owned()), (2, "B".to_owned())]),
        BTreeMap::new(),
    ];
    let content = b"BT\n/F1 10 Tf\n[<0001>] TJ\n\
        /Span <<\n  /ActualText <FEFF6F22D83D DC8E>\n>> BDC\n\
        [<00020000>] TJ\n2 Ts\n[4 <0001>] TJ\nEMC\n[<0002>] TJ\nET";
    let page = ops(content, &texts);
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].text, "A漢💎B");
    assert_eq!(page[0].gids, [1, 2, 0, 1, 2]);
    assert_eq!(page[0].adjust, 4.0);
}

/// Escapes in the literal replacement are bytes. Without a span the same glyphs give
/// just the letters in the map, so a dropped span loses the missing character.
#[test]
fn literal_actual_text_and_unmarked_glyphs_read_back_separately() {
    let texts = [
        BTreeMap::new(),
        BTreeMap::from([(1, "A".to_owned()), (2, "B".to_owned())]),
    ];
    let content = b"BT\n/F2 10 Tf\n/Span << /ActualText (ID\\(2\\)\\\\\\101) >> BDC\n\
        [<000100000002>] TJ\nEMC\nET\nBT\n/F2 10 Tf\n[<000100000002>] TJ\nET";
    let page = ops(content, &texts);
    assert_eq!(page.len(), 2);
    assert_eq!(page[0].text, "ID(2)\\A");
    assert_eq!(page[1].text, "AB");
    assert_eq!(page[0].gids, [1, 0, 2]);
    assert_eq!(page[1].gids, page[0].gids);
}

#[test]
#[should_panic(expected = "ActualText must cover glyphs")]
fn actual_text_outside_the_glyphs_is_rejected() {
    let content = b"BT\n/Span << /ActualText (xyz) >> BDC\nEMC\n[<0000>] TJ\nET";
    ops(content, &Texts::default());
}

/// The page dictionary precedes its content stream in the sheet's object table.
pub(in crate::cut_sheet) const fn page_object(page: i32) -> i32 {
    FIRST_PAGE_REF + 2 * page
}

/// The texts of every page of `pdf`.
pub(in crate::cut_sheet) fn pdf_ops(pdf: &[u8]) -> Vec<Vec<Op>> {
    let texts = [cmap(pdf, 0), cmap(pdf, 1)];
    let tree = String::from_utf8_lossy(pdf).into_owned();
    let pages: i32 = tree
        .split("/Count ")
        .nth(1)
        .and_then(|rest| {
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .ok()
        })
        .expect("the page tree counts its pages");
    (0..pages)
        .map(|page| ops(stream_bytes(pdf, page_object(page) + 1), &texts))
        .collect()
}

/// Every text of every page of `pdf`.
pub(in crate::cut_sheet) fn all_texts(pdf: &[u8]) -> Vec<String> {
    pdf_ops(pdf)
        .into_iter()
        .flatten()
        .map(|op| op.text)
        .collect()
}
