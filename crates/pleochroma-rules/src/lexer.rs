//! A small lexer: it tells, for every byte of a source text, whether it is code, a comment or
//! the text of a string or character literal.
//!
//! It knows line comments, nested block comments, strings with escapes, raw strings
//! (`r#"..."#`), byte and C strings, and it tells a character literal from a lifetime.

use std::ops::Range;

/// What a byte of the source text belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Code,
    Comment,
    Text,
}

/// The language whose tokens the lexer follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    Rust,
    Slint,
    Wgsl,
}

/// True for a byte that can be part of an identifier or a word (letters, digits, `_` and every
/// byte of a non-ASCII character).
pub const fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// One [`Kind`] per byte of `src`.
pub fn classify(src: &str, syntax: Syntax) -> Vec<Kind> {
    walk(src, syntax).kinds
}

/// Byte spans of string literals, in opening order. Character literals are omitted.
#[must_use]
pub fn literal_spans(src: &str, syntax: Syntax) -> Vec<Range<usize>> {
    walk(src, syntax).strings
}

pub struct Lexed {
    pub kinds: Vec<Kind>,
    pub strings: Vec<Range<usize>>,
    pub comments: Vec<Range<usize>>,
}

pub fn walk(src: &str, syntax: Syntax) -> Lexed {
    let bytes = src.as_bytes();
    let mut kinds = vec![Kind::Code; src.len()];
    let mut spans = Vec::new();
    let mut comments = Vec::new();
    let mut at = 0;
    while at < src.len() {
        if syntax == Syntax::Slint && bytes[at] == b'"' {
            at = slint_string(bytes, at, &mut kinds, &mut spans, &mut comments);
        } else if let Some((kind, end)) = token_at(src, at, syntax) {
            let end = end.min(src.len());
            kinds[at..end].fill(kind);
            if kind == Kind::Comment {
                comments.push(at..end);
            }
            if kind == Kind::Text
                && bytes[at..end].iter().find(|&&byte| matches!(byte, b'"' | b'\'')) == Some(&b'"')
            {
                spans.push(at..end);
            }
            at = end.max(at + 1);
        } else {
            at += 1;
        }
    }
    Lexed { kinds, strings: spans, comments }
}

fn slint_string(
    bytes: &[u8],
    at: usize,
    kinds: &mut [Kind],
    spans: &mut Vec<Range<usize>>,
    comments: &mut Vec<Range<usize>>,
) -> usize {
    let index = spans.len();
    spans.push(at..at);
    kinds[at] = Kind::Text;
    let mut pos = at + 1;
    while pos < bytes.len() {
        kinds[pos] = Kind::Text;
        match bytes[pos] {
            b'"' => {
                pos += 1;
                break;
            }
            b'\\' if bytes.get(pos + 1) == Some(&b'{') => {
                kinds[pos + 1] = Kind::Text;
                pos = slint_expression(bytes, pos + 2, kinds, spans, comments);
            }
            b'\\' if pos + 1 < bytes.len() => {
                kinds[pos + 1] = Kind::Text;
                pos += 2;
            }
            _ => pos += 1,
        }
    }
    spans[index].end = pos;
    pos
}

fn slint_expression(
    bytes: &[u8],
    mut pos: usize,
    kinds: &mut [Kind],
    spans: &mut Vec<Range<usize>>,
    comments: &mut Vec<Range<usize>>,
) -> usize {
    let mut depth = 1;
    while pos < bytes.len() {
        match (bytes[pos], bytes.get(pos + 1)) {
            (b'"', _) => pos = slint_string(bytes, pos, kinds, spans, comments),
            (b'/', Some(b'/' | b'*')) => {
                let end = if bytes[pos + 1] == b'/' {
                    line_end(bytes, pos)
                } else {
                    block_end(bytes, pos)
                };
                kinds[pos..end].fill(Kind::Comment);
                comments.push(pos..end);
                pos = end;
            }
            (b'{', _) => {
                depth += 1;
                pos += 1;
            }
            (b'}', _) => {
                depth -= 1;
                if depth == 0 {
                    kinds[pos] = Kind::Text;
                    return pos + 1;
                }
                pos += 1;
            }
            _ => pos += 1,
        }
    }
    pos
}

/// `src` with every character whose kind `keep` rejects replaced by a space. Newlines stay, so
/// the result has the same lines as `src` (but not the same byte offsets).
pub fn masked(src: &str, kinds: &[Kind], keep: impl Fn(Kind) -> bool) -> String {
    src.char_indices()
        .map(|(at, ch)| {
            if ch == '\n' || keep(kinds[at]) {
                ch
            } else {
                ' '
            }
        })
        .collect()
}

fn token_at(src: &str, at: usize, syntax: Syntax) -> Option<(Kind, usize)> {
    let bytes = src.as_bytes();
    match bytes[at] {
        b'/' => match bytes.get(at + 1) {
            Some(b'/') => Some((Kind::Comment, line_end(bytes, at))),
            Some(b'*') => Some((Kind::Comment, block_end(bytes, at))),
            _ => None,
        },
        b'"' => Some((Kind::Text, string_end(bytes, at + 1))),
        _ if syntax == Syntax::Rust => rust_token_at(src, at),
        _ => None,
    }
}

fn rust_token_at(src: &str, at: usize) -> Option<(Kind, usize)> {
    let bytes = src.as_bytes();
    match bytes[at] {
        b'\'' => char_end(src, at).map(|end| (Kind::Text, end)),
        b'r' | b'b' | b'c' if at == 0 || !is_word_byte(bytes[at - 1]) => prefixed_end(src, at),
        _ => None,
    }
}

fn line_end(bytes: &[u8], at: usize) -> usize {
    bytes[at..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(bytes.len(), |offset| at + offset)
}

fn block_end(bytes: &[u8], at: usize) -> usize {
    let mut depth = 1_usize;
    let mut pos = at + 2;
    while pos < bytes.len() {
        match (bytes[pos], bytes.get(pos + 1)) {
            (b'/', Some(b'*')) => {
                depth += 1;
                pos += 2;
            }
            (b'*', Some(b'/')) => {
                depth -= 1;
                pos += 2;
                if depth == 0 {
                    return pos;
                }
            }
            _ => pos += 1,
        }
    }
    bytes.len()
}

/// The end (exclusive) of a string whose content starts at `pos`.
const fn string_end(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() {
        match bytes[pos] {
            b'\\' => pos += 2,
            b'"' => return pos + 1,
            _ => pos += 1,
        }
    }
    bytes.len()
}

/// The end (exclusive) of a raw string whose content starts at `pos`, closed by a quote and
/// `hashes` hash signs.
fn raw_end(bytes: &[u8], mut pos: usize, hashes: usize) -> usize {
    while pos < bytes.len() {
        if bytes[pos] == b'"'
            && bytes[pos + 1..]
                .iter()
                .take(hashes)
                .filter(|&&byte| byte == b'#')
                .count()
                == hashes
        {
            return pos + 1 + hashes;
        }
        pos += 1;
    }
    bytes.len()
}

/// A raw string (`r`, `br`, `cr`), or a byte or C string or byte character (`b"`, `c"`, `b'`)
/// that starts at `at`.
fn prefixed_end(src: &str, at: usize) -> Option<(Kind, usize)> {
    let bytes = src.as_bytes();
    let mut pos = at;
    if matches!(bytes[pos], b'b' | b'c') {
        pos += 1;
    }
    if bytes.get(pos) == Some(&b'r') {
        pos += 1;
        let hashes = bytes[pos..]
            .iter()
            .take_while(|&&byte| byte == b'#')
            .count();
        pos += hashes;
        return (bytes.get(pos) == Some(&b'"'))
            .then(|| (Kind::Text, raw_end(bytes, pos + 1, hashes)));
    }
    if pos == at {
        return None;
    }
    match bytes.get(pos) {
        Some(b'"') => Some((Kind::Text, string_end(bytes, pos + 1))),
        Some(b'\'') => char_end(src, pos).map(|end| (Kind::Text, end)),
        _ => None,
    }
}

/// The end (exclusive) of the character literal that starts at the quote `at`, or `None` when
/// the quote opens a lifetime.
fn char_end(src: &str, at: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let first = src[at + 1..].chars().next()?;
    match first {
        '\\' => {
            let mut pos = at + 3;
            while pos < bytes.len() && pos - at <= 12 && bytes[pos] != b'\n' {
                if bytes[pos] == b'\'' {
                    return Some(pos + 1);
                }
                pos += 1;
            }
            None
        }
        '\'' | '\n' => None,
        other => {
            let after = at + 1 + other.len_utf8();
            (bytes.get(after) == Some(&b'\'')).then_some(after + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, Syntax, classify, literal_spans, masked};

    #[test]
    fn literal_spans_hold_every_string_and_no_character() {
        let rust = r##"let a = 'x'; let b = "s"; let c = br#"q"q"#; let d = b'"'; let e = c"z"; fn f<'a>() {}"##;
        let cases: &[(&str, Syntax, &[&str])] = &[
            (rust, Syntax::Rust, &[r#""s""#, r##"br#"q"q"#"##, r#"c"z""#]),
            ("// \"x\"\nlet a = 1;", Syntax::Wgsl, &[]),
        ];
        for &(src, syntax, expected) in cases {
            let kinds = classify(src, syntax);
            let spans = literal_spans(src, syntax);
            assert!(spans.iter().all(|span| kinds[span.clone()].iter().all(|&k| k == Kind::Text)));
            assert_eq!(spans.into_iter().map(|span| &src[span]).collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn a_slint_interpolation_is_code_and_the_string_goes_on_after_it() {
        let cases: &[(&str, &[&str], &str)] = &[
            (
                r#"text: "a \{ x ? "b" : "c}" } d"; // e"#,
                &[r#""a \{ x ? "b" : "c}" } d""#, r#""b""#, r#""c}""#],
                "text: x ? : ;",
            ),
            (
                r#"a: "\{ f("q\"}") } y"; b: "z";"#,
                &[r#""\{ f("q\"}") } y""#, r#""q\"}""#, r#""z""#],
                "a: f( ) ; b: ;",
            ),
            (r#"a: "\{ f({ k: 1 }) } y"; b"#, &[r#""\{ f({ k: 1 }) } y""#], "a: f({ k: 1 }) ; b"),
            (r#"a: "\{ x /* } */ } y"; b"#, &[r#""\{ x /* } */ } y""#], "a: x ; b"),
            ("a: \"\\{ x // }\n} y\"; b", &["\"\\{ x // }\n} y\""], "a: x ; b"),
            (r#"a: "\\{b"; c"#, &[r#""\\{b""#], "a: ; c"),
            (r#"a: "p\"q"; c"#, &[r#""p\"q""#], "a: ; c"),
            (r#"a: "";"#, &[r#""""#], "a: ;"),
            (r#"a: "abc"#, &[r#""abc"#], "a:"),
            (r#"a: "\{ x"#, &[r#""\{ x"#], "a: x"),
            (r#"a: "abc\"#, &[r#""abc\"#], "a:"),
        ];
        for &(src, expected_literals, code) in cases {
            let literals: Vec<_> = literal_spans(src, Syntax::Slint)
                .into_iter()
                .map(|span| &src[span])
                .collect();
            let kinds = classify(src, Syntax::Slint);
            let masked = masked(src, &kinds, |kind| kind == Kind::Code);
            assert_eq!(literals, expected_literals, "{src}");
            assert_eq!(masked.split_whitespace().collect::<Vec<_>>().join(" "), code, "{src}");
        }
        let src = cases[0].0;
        assert_eq!(classify(src, Syntax::Slint)[src.len() - 1], Kind::Comment);
    }
}
