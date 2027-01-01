use std::{ops::Range, path::Path};

use crate::lexer::{Kind, Lexed, Syntax, masked, walk};

/// A Rust, Slint, or WGSL file with normalized line endings and classified source.
#[derive(Clone, Debug)]
pub struct SourceText {
    path: String,
    text: String,
    kinds: Vec<Kind>,
    strings: Vec<Range<usize>>,
    comments: Vec<Range<usize>>,
    syntax: Syntax,
}

/// A decoded string with its original byte range and one-based line number.
#[derive(Debug, PartialEq, Eq)]
pub struct Literal {
    pub line: usize,
    pub span: Range<usize>,
    pub text: String,
    pub import: bool,
}

/// The comment text on one line, with its marker removed.
#[derive(Debug, PartialEq, Eq)]
pub struct Comment {
    pub line: usize,
    pub text: String,
    pub doc: bool,
    pub starts_paragraph: bool,
}

impl SourceText {
    /// Reads a supported file, dropping its leading BOM and normalizing CRLF to LF.
    #[must_use]
    pub fn new(path: &str, text: &str) -> Option<Self> {
        let syntax = match Path::new(path).extension()?.to_str()? {
            "rs" => Syntax::Rust,
            "slint" => Syntax::Slint,
            "wgsl" => Syntax::Wgsl,
            _ => return None,
        };
        let text = text
            .strip_prefix('\u{feff}')
            .unwrap_or(text)
            .replace("\r\n", "\n");
        let Lexed {
            kinds,
            strings,
            comments,
        } = walk(&text, syntax);
        Some(Self {
            path: path.to_owned(),
            text,
            kinds,
            strings,
            comments,
            syntax,
        })
    }

    /// The caller's path for this file.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The source language selected when this file was parsed.
    #[must_use]
    pub const fn syntax(&self) -> Syntax {
        self.syntax
    }

    /// The normalized text, whose byte offsets are used by literal spans and code ranges.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Blanks comments and literals. Character positions and lines stay aligned with `text()`.
    #[must_use]
    pub fn code(&self) -> String {
        self.code_in(0..self.text.len())
    }

    /// Blanks comments, keeping character positions and lines aligned with `text()`.
    #[must_use]
    pub fn code_and_strings(&self) -> String {
        masked(&self.text, &self.kinds, |kind| kind != Kind::Comment)
    }

    /// The code and string view, with Slint code underscores written as hyphens.
    #[must_use]
    pub fn folded(&self) -> String {
        if self.syntax != Syntax::Slint {
            return self.code_and_strings();
        }
        self.text
            .char_indices()
            .map(|(at, ch)| match self.kinds[at] {
                Kind::Comment if ch != '\n' => ' ',
                Kind::Code if ch == '_' => '-',
                _ => ch,
            })
            .collect()
    }

    /// The code and strings of the block behind `head`, folded.
    ///
    /// `head` is searched in [`SourceText::code_and_strings`] with white space folded on both
    /// sides, so a head in a comment or a string is none. A head that starts with a name counts
    /// only where no letter, digit, `_` or `-` stands before it. The block is the first `{` behind
    /// the head, returned without its braces. `None` when `head` is empty, is not in the code,
    /// stands there twice, has no block (a `;` or `}` outside round and square brackets comes
    /// first) or its block never closes.
    #[must_use]
    pub fn block_after(&self, head: &str) -> Option<String> {
        let code: Vec<char> = self.code().chars().collect();
        let view: Vec<char> = self.code_and_strings().chars().collect();
        let head: Vec<char> = flat(head).chars().collect();
        let (start, end) = sole_head(&code, &view, &head)?;
        let open = block_open(&code, start, end)?;
        let close = block_close(&code, open)?;
        Some(flat(&view[open + 1..close].iter().collect::<String>()))
    }

    /// Blanks comments and literals within a byte range of `text()`.
    ///
    /// # Panics
    ///
    /// The range must be in bounds and start and end at character boundaries.
    #[must_use]
    pub fn code_in(&self, range: Range<usize>) -> String {
        masked(&self.text[range.clone()], &self.kinds[range], |kind| {
            kind == Kind::Code
        })
    }

    /// Replaces gated Rust items with empty lines so all other lines keep their numbers.
    #[must_use]
    pub fn without_test_items(&self, off_features: &[&str]) -> Self {
        if self.syntax != Syntax::Rust {
            return self.clone();
        }
        let shipped = crate::production_part::shipped_lines(&self.text, off_features);
        let mut text = String::with_capacity(self.text.len());
        for (line, keep) in self.text.split_inclusive('\n').zip(shipped) {
            if keep {
                text.push_str(line);
            } else {
                text.push('\n');
            }
        }
        let Lexed {
            kinds,
            strings,
            comments,
        } = walk(&text, self.syntax);
        Self {
            path: self.path.clone(),
            text,
            kinds,
            strings,
            comments,
            syntax: self.syntax,
        }
    }

    /// Byte ranges of string literals in [the normalized text](Self::text), in opening order.
    /// Ranges include delimiters and may overlap when a Slint interpolation contains a string.
    #[must_use]
    pub fn string_spans(&self) -> &[Range<usize>] {
        &self.strings
    }

    /// Strings in opening order. A Slint import path is flagged separately.
    #[must_use]
    pub fn literals(&self) -> Vec<Literal> {
        let spans = self.string_spans();
        let newlines: Vec<_> = self.text.match_indices('\n').map(|(at, _)| at).collect();
        spans
            .iter()
            .map(|span| {
                let import = self.syntax == Syntax::Slint && self.follows_import(span.start);
                Literal {
                    line: newlines.partition_point(|&at| at < span.start) + 1,
                    text: self.decoded(span.clone(), spans),
                    span: span.clone(),
                    import,
                }
            })
            .collect()
    }

    fn follows_import(&self, at: usize) -> bool {
        let preceding = self.text[..at]
            .char_indices()
            .rev()
            .skip_while(|&(pos, ch)| self.kinds[pos] == Kind::Comment || ch.is_whitespace());
        let mut word = preceding.take_while(|&(pos, ch)| {
            self.kinds[pos] == Kind::Code && (ch.is_alphanumeric() || matches!(ch, '_' | '-'))
        });
        let Some((end, last)) = word.next() else {
            return false;
        };
        let start = word.last().map_or(end, |(pos, _)| pos);
        matches!(&self.text[start..end + last.len_utf8()], "from" | "import")
    }

    fn decoded(&self, span: Range<usize>, spans: &[Range<usize>]) -> String {
        let literal = &self.text[span.clone()];
        let Some((prefix, body)) = literal.split_once('"') else {
            return String::new();
        };
        if prefix.contains('r') {
            let suffix = format!(
                "\"{}",
                "#".repeat(prefix.bytes().filter(|&b| b == b'#').count())
            );
            return body.strip_suffix(&suffix).unwrap_or(body).to_owned();
        }
        let start = span.start + prefix.len() + 1;
        let mut chars = body.char_indices().peekable();
        let mut out = String::new();
        while let Some((_, ch)) = chars.next() {
            if ch == '"' {
                break;
            }
            if ch != '\\' {
                out.push(ch);
                continue;
            }
            match chars.next() {
                Some((_, 'n' | 'r' | 't')) => out.push(' '),
                Some((_, 'u')) => {
                    let digits: String = chars
                        .by_ref()
                        .map(|(_, ch)| ch)
                        .skip_while(|&ch| ch == '{')
                        .take_while(|&ch| ch != '}')
                        .filter(|&ch| ch != '_')
                        .collect();
                    out.extend(
                        u32::from_str_radix(&digits, 16)
                            .ok()
                            .and_then(char::from_u32),
                    );
                }
                Some((_, '\n')) => while chars.next_if(|&(_, ch)| ch.is_whitespace()).is_some() {},
                Some((at, '{')) if self.syntax == Syntax::Slint => {
                    let open = start + at;
                    let end = self.interpolation_end(open + 1..span.end, spans);
                    out.push_str(&self.text[open..end]);
                    while chars.next_if(|&(at, _)| start + at < end).is_some() {}
                }
                Some((_, other)) => out.push(other),
                None => {}
            }
        }
        out
    }

    fn interpolation_end(&self, range: Range<usize>, spans: &[Range<usize>]) -> usize {
        let mut at = range.start;
        let mut nested = spans
            .iter()
            .skip(spans.partition_point(|span| span.start < at))
            .peekable();
        let bytes = self.text.as_bytes();
        while at < range.end {
            if let Some(span) = nested.next_if(|span| span.start == at) {
                at = span.end;
                while nested.next_if(|inner| inner.start < at).is_some() {}
            } else if bytes[at] == b'}' && self.kinds[at] == Kind::Text {
                return at + 1;
            } else {
                at += 1;
            }
        }
        range.end
    }

    /// Comment text per line. Empty comment lines delimit paragraphs.
    #[must_use]
    pub fn comments(&self) -> Vec<Comment> {
        let mut comments = Vec::new();
        let mut previous = None;
        let mut start = 0;
        let mut token = 0;
        for (index, line) in self.text.split_inclusive('\n').enumerate() {
            let end = start + line.len();
            let number = index + 1;
            let mut parts = Vec::new();
            let mut doc = false;
            let mut has_comment = false;
            while let Some(span) = self.comments.get(token).filter(|span| span.start < end) {
                has_comment = true;
                let (part, is_doc) = comment_part(&self.text, span, start..end);
                parts.extend((!part.is_empty()).then_some(part));
                doc |= is_doc;
                if span.end > end {
                    break;
                }
                token += 1;
            }
            if has_comment {
                comments.push(Comment {
                    line: number,
                    starts_paragraph: previous != Some(number - 1),
                    doc,
                    text: parts.join(" "),
                });
                previous = (!parts.is_empty()).then_some(number);
            }
            start = end;
        }
        comments
    }
}

fn comment_part<'a>(source: &'a str, span: &Range<usize>, line: Range<usize>) -> (&'a str, bool) {
    let token = &source[span.clone()];
    let mut text = source[span.start.max(line.start)..span.end.min(line.end)].trim();
    if token.starts_with("/*") {
        if line.start <= span.start {
            text = text.strip_prefix("/*").unwrap_or(text);
        }
        if span.end <= line.end {
            text = text.strip_suffix("*/").unwrap_or(text);
        }
        (text.trim_start_matches('*').trim(), false)
    } else {
        let doc =
            token.starts_with("//!") || (token.starts_with("///") && !token.starts_with("////"));
        let text = text
            .strip_prefix("//!")
            .unwrap_or_else(|| text.trim_start_matches('/'));
        (text.trim(), doc)
    }
}

fn in_name(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-')
}

/// `view` with its white space folded, and the place in `view` of each character left.
fn fold_places(view: &[char]) -> (Vec<char>, Vec<usize>) {
    let mut folded = Vec::new();
    let mut places = Vec::new();
    for (at, &ch) in view.iter().enumerate() {
        if !ch.is_whitespace() {
            folded.push(ch);
            places.push(at);
        } else if folded.last().is_some_and(|&last| last != ' ') {
            folded.push(' ');
            places.push(at);
        }
    }
    (folded, places)
}

/// The character range of the only place outside strings where the folded `head` stands.
fn sole_head(code: &[char], view: &[char], head: &[char]) -> Option<(usize, usize)> {
    let first = *head.first()?;
    let (folded, places) = fold_places(view);
    let mut found = folded
        .windows(head.len())
        .enumerate()
        .filter(|&(at, window)| {
            let after_name = at
                .checked_sub(1)
                .is_some_and(|before| in_name(folded[before]));
            window == head && code[places[at]] == first && !(in_name(first) && after_name)
        });
    let (at, _) = found.next()?;
    found
        .next()
        .is_none()
        .then(|| (places[at], places[at + head.len() - 1] + 1))
}

/// The `{` behind the head at `start..end`, unless a `;` or `}` outside brackets comes first.
fn block_open(code: &[char], start: usize, end: usize) -> Option<usize> {
    let mut depth = 0_i32;
    for (at, &ch) in code.iter().enumerate().skip(start) {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' if at >= end => return Some(at),
            ';' | '}' if at >= end && depth <= 0 => return None,
            _ => {}
        }
    }
    None
}

/// The `}` that closes the `{` at `open`.
fn block_close(code: &[char], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, &ch) in code.iter().enumerate().skip(open) {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

/// Collapses whitespace runs to spaces and trims both ends.
#[must_use]
pub fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text without any white space, for a fact that must hold however the code is wrapped.
#[must_use]
pub fn squeezed(text: &str) -> String {
    text.split_whitespace().collect()
}

#[cfg(test)]
mod tests {
    use super::{Comment, SourceText, Syntax, squeezed};

    #[test]
    fn the_source_language_and_ranges_refer_to_normalized_text() {
        for (path, syntax) in [
            ("a.rs", Syntax::Rust),
            ("a.slint", Syntax::Slint),
            ("a.wgsl", Syntax::Wgsl),
        ] {
            let source =
                SourceText::new(path, "\u{feff}// 石\r\n  \"quoted\"").expect("read sample");
            assert_eq!(source.syntax(), syntax);
            let [span] = source.string_spans() else {
                panic!("{path}: one string range expected");
            };
            assert_eq!(span, &(9..17), "{path}");
            assert_eq!(&source.text()[span.clone()], "\"quoted\"", "{path}");
        }
    }

    #[test]
    fn a_squeezed_text_has_no_white_space() {
        assert_eq!(squeezed(" let a =\r\n\tf( b );\u{a0}"), "leta=f(b);");
        assert_eq!(squeezed(" \n"), "");
    }

    #[test]
    fn the_source_reader_tells_code_strings_and_comments_apart() {
        let sample = r##"/* a /* b */ "no" */
let a = "s // t"; // c
let b = r#"q\n"u"#;
let c = br#"x"#;
fn f<'a>(x: &'a str) {}
let d = "one \
    two";
let e = "\u{b0}\n\t\"\u{110000}";
let f = "open
"##;
        for text in [
            sample.to_owned(),
            sample.replace('\n', "\r\n"),
            format!("\u{feff}{sample}"),
        ] {
            let source = SourceText::new("a.rs", &text).unwrap_or_else(|| panic!("read sample"));
            let literals: Vec<_> = source
                .literals()
                .into_iter()
                .map(|lit| (lit.line, lit.text, lit.import))
                .collect();
            assert_eq!(
                literals,
                [
                    (2, "s // t".to_owned(), false),
                    (3, "q\\n\"u".to_owned(), false),
                    (4, "x".to_owned(), false),
                    (6, "one two".to_owned(), false),
                    (8, "°  \"".to_owned(), false),
                    (9, "open\n".to_owned(), false),
                ]
            );
            assert_eq!(
                source.comments(),
                [
                    Comment {
                        line: 1,
                        text: "a /* b */ \"no\"".to_owned(),
                        doc: false,
                        starts_paragraph: true
                    },
                    Comment {
                        line: 2,
                        text: "c".to_owned(),
                        doc: false,
                        starts_paragraph: false
                    },
                ]
            );
            let code = source.code();
            let strings = source.code_and_strings();
            assert_eq!(code.lines().nth(1), Some("let a =         ;     "));
            assert_eq!(
                strings.lines().nth(1).map(str::trim),
                Some("let a = \"s // t\";")
            );
            assert!(!source.text().contains(['\r', '\u{feff}']));
            assert_eq!(code.chars().count(), source.text().chars().count());
            assert_eq!(strings.chars().count(), source.text().chars().count());
        }
    }

    #[test]
    fn comment_markers_are_read_independently_on_shared_lines() {
        let text = "/* a *//// Docs\n/* a *//* b */\n/* multi\n * line /* nested */\n */\n//! inner\n/// outer\n//// plain\n";
        let source = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        let actual: Vec<_> = source
            .comments()
            .into_iter()
            .map(|c| (c.text, c.doc, c.starts_paragraph))
            .collect();
        let expected = [
            ("a Docs", true, true),
            ("a b", false, false),
            ("multi", false, false),
            ("line /* nested */", false, false),
            ("", false, false),
            ("inner", true, true),
            ("outer", true, false),
            ("plain", false, false),
        ];
        assert_eq!(
            actual,
            expected.map(|(text, doc, starts)| (text.to_owned(), doc, starts))
        );
    }

    #[test]
    fn comment_lines_know_doc_comments_and_paragraphs() {
        let text = "/// First.\n/// second\n///\n/// Third.\n//// four\n\nlet x = 1; // five\n//! six\nlet y = 2;\n/* seven\n * eight */";
        let source = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        let actual: Vec<_> = source
            .comments()
            .into_iter()
            .map(|c| (c.line, c.text, c.doc, c.starts_paragraph))
            .collect();
        let expected = [
            (1, "First.", true, true),
            (2, "second", true, false),
            (3, "", true, false),
            (4, "Third.", true, true),
            (5, "four", false, false),
            (7, "five", false, true),
            (8, "six", true, false),
            (10, "seven", false, true),
            (11, "eight", false, false),
        ];
        assert_eq!(
            actual,
            expected.map(|(line, text, doc, starts)| (line, text.to_owned(), doc, starts))
        );
        let no_comment =
            SourceText::new("a.rs", "let x = 1;").unwrap_or_else(|| panic!("read sample"));
        assert_eq!(no_comment.comments(), [] as [super::Comment; 0]);
        assert_eq!(super::flat(""), "");
        assert_eq!(super::flat(" a\n\t b "), "a b");
    }

    #[test]
    fn a_block_is_found_by_its_head_and_a_comment_is_none() {
        struct Case {
            source: &'static str,
            head: &'static str,
            block: Option<&'static str>,
        }
        let case = |source, head, block| Case {
            source,
            head,
            block,
        };
        let cases = [
            case(
                "fn a(x: [u8; 4]) -> u8 { let s = \"}\"; if x[0] == 1 { 1 } else { 2 } }",
                "fn a(",
                Some("let s = \"}\"; if x[0] == 1 { 1 } else { 2 }"),
            ),
            case(
                "fn\n    w(\n    a: u8,\n) {\n    1\n}",
                "fn w( a: u8, )",
                Some("1"),
            ),
            case("fn e() {}", "fn e()", Some("")),
            case("fn k() { 1 /* } */ }", "fn k()", Some("1")),
            case("// fn c() { 1 }", "fn c()", None),
            case("let s = \"fn c() { 1 }\";", "fn c()", None),
            case("fn t() { 1 } mod m { fn t() { 2 } }", "fn t()", None),
            case("fn d(); fn f() { 1 }", "fn d(", None),
            case("mod m { fn g() } fn f() { 1 }", "fn g(", None),
            case("fn u() { 1", "fn u()", None),
            case("fn ba() { 1 }", "a()", None),
            case("fn a() { 1 }", "fn z(", None),
            case("fn a() { 1 }", "", None),
        ];
        for Case {
            source,
            head,
            block,
        } in cases
        {
            for text in [source.to_owned(), source.replace('\n', "\r\n")] {
                let read = SourceText::new("a.rs", &text).unwrap_or_else(|| panic!("read sample"));
                assert_eq!(read.block_after(head).as_deref(), block, "{text} | {head}");
            }
        }
        let text = "changed wanted => { if self.wanted { self.take_focus(); } }";
        let slint = SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(
            slint.block_after("changed wanted =>").as_deref(),
            Some("if self.wanted { self.take_focus(); }")
        );
    }

    #[test]
    fn a_function_without_an_end_is_an_error() {
        for (text, block) in [
            ("fn release() {\n    a();\n", None),
            (
                "fn release() {\n    a();\n}\nfn other() { guide(); }",
                Some("a();"),
            ),
        ] {
            let read = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
            assert_eq!(read.block_after("fn release()").as_deref(), block, "{text}");
        }
    }

    #[test]
    fn a_slint_source_gives_import_paths_and_interpolations() {
        let text =
            r#"import { A } from "x.slint"; import "y.slint"; Text { text: "Show \{n} x"; }"#;
        let source = SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample"));
        let actual: Vec<_> = source
            .literals()
            .into_iter()
            .map(|lit| (lit.text, lit.import))
            .collect();
        let expected = [("x.slint", true), ("y.slint", true), ("Show {n} x", false)];
        assert_eq!(
            actual,
            expected.map(|(text, import)| (text.to_owned(), import))
        );
        let text = r#"root.a_b: "tier_table" + root.c_d;"#;
        let source = SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(source.folded(), r#"root.a-b: "tier_table" + root.c-d;"#);
        assert_eq!(source.code_in(0..8), "root.a_b");
        assert_eq!(
            source.code_in(0..text.len()),
            "root.a_b:              + root.c_d;"
        );
        for path in ["a.rs", "a.slint", "a.wgsl"] {
            assert!(SourceText::new(path, "").is_some(), "{path}");
        }
        for path in ["a.toml", "a", "a.md"] {
            assert!(SourceText::new(path, "").is_none(), "{path}");
        }
    }

    #[test]
    fn the_slint_reader_keeps_imports_interpolation_and_character_positions() {
        let text = r#"import { A } from "a.slint";
import "b.slint";
two_words: "石 \{ condition_is_set ? "a\n" : "b" } end"; // 石
"#;
        let source = SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample"));
        let literals = source.literals();
        assert_eq!(
            literals.iter().map(|lit| lit.import).collect::<Vec<_>>(),
            [true, true, false, false, false]
        );
        assert_eq!(
            literals[2].text,
            r#"石 { condition_is_set ? "a\n" : "b" } end"#
        );
        let spans = source.string_spans();
        let raw: Vec<_> = spans
            .iter()
            .map(|span| &source.text()[span.clone()])
            .collect();
        assert_eq!(
            raw,
            [
                r#""a.slint""#,
                r#""b.slint""#,
                r#""石 \{ condition_is_set ? "a\n" : "b" } end""#,
                r#""a\n""#,
                r#""b""#,
            ]
        );
        assert!(spans[2].start < spans[3].start && spans[4].end < spans[2].end);
        assert!(source.folded().contains("two-words"));
        assert!(source.folded().contains("condition-is-set"));
        assert_eq!(source.folded().chars().count(), text.chars().count());
    }
}
