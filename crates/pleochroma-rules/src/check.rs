//! The rules themselves, applied to one file given as bytes.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Breach, ENCODING, FILE_LENGTH, LINT_ATTRIBUTE, LINTS_TABLE, MAX_FILE_LINES, PATH_ATTRIBUTE,
    SPELLING, THREAD_SPAWN, WORDING,
    function_length::wgsl_function_length,
    lexer::{Kind, Syntax, classify, is_word_byte, masked},
    manifest::{Setting, Value, settings},
    path_attribute::path_attribute_lines,
};

/// Words that the docs never use.
///
/// They are checked in `.md` files (READMEs, the manual), the string literals and
/// doc comments (code spans excluded) of `.rs` and `.slint` files, and the `description` of a
/// `Cargo.toml`. Identifiers, code and plain comments are exempt.
///
/// A match is a whole word in any case. [`FORBIDDEN_STEMS`] lists the
/// word starts that are forbidden whatever follows them.
pub const FORBIDDEN_WORDS: [&str; 11] = [
    concat!("fluor", "escence"),
    concat!("fluor", "escent"),
    concat!("uv", " lamp"),
    concat!("uv", " lamps"),
    concat!("ultra", "violet lamp"),
    concat!("ultra", "violet lamps"),
    concat!("a", "i"),
    concat!("machine", " learning"),
    concat!("train", "er"),
    concat!("be", "ta"),
    concat!("neu", "ral"),
];

/// Word starts that the docs never use.
///
/// A match is a word or phrase that begins with the stem, whatever follows. Any case; white space and a hyphen between the words of a phrase are the
/// same, also across a line break. The bare words "UV" and "ultraviolet" stay allowed.
pub const FORBIDDEN_STEMS: [&str; 7] = [
    concat!("fluor", "esc"),
    concat!("train", "er"),
    concat!("machine", " learn"),
    concat!("uv", " lamp"),
    concat!("uv", " light"),
    concat!("ultra", "violet lamp"),
    concat!("ultra", "violet light"),
];

/// The spelling that is not used.
pub const FORBIDDEN_SPELLING: &str = concat!("col", "our");

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// The call that the thread rule forbids in code.
const SPAWN_CALL: &str = "thread::spawn";

/// Which rules apply to a file besides the ones every file gets (encoding, spelling).
#[derive(Clone, Copy, Debug)]
pub struct Rules<'a> {
    /// Extensions (without the dot) whose files are held to [`MAX_FILE_LINES`].
    pub length_extensions: &'a [&'a str],
    /// Whether `thread::spawn` in code is a breach.
    pub thread_spawn: bool,
    /// Whether a `path` attribute on a module (`#[path = ..]`, `cfg_attr(.., path = ..)`) in
    /// code is a breach.
    pub path_attribute: bool,
}

impl Rules<'static> {
    /// File length for the source files, `.rs` and `.slint` (documents such as a README are
    /// not held to it); no thread rule.
    pub const DEFAULT: Self = Self {
        length_extensions: &["rs", "slint"],
        thread_spawn: false,
        path_attribute: false,
    };
}

pub fn breach(path: &str, line: usize, rule: &'static str, text: &str) -> Breach {
    Breach {
        path: path.to_owned(),
        line,
        rule,
        text: text.to_owned(),
        words: Vec::new(),
    }
}

pub fn extension(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or("", |(_, ext)| ext)
}

/// Checks one file given as bytes. `path` only names the file in the breaches and selects the
/// language by its extension.
#[must_use]
pub fn check_source(path: &str, bytes: &[u8], rules: &Rules<'_>) -> Vec<Breach> {
    let mut out = Vec::new();
    let text_bytes = bytes.strip_prefix(BOM).map_or(bytes, |rest| {
        out.push(breach(path, 1, ENCODING, "byte order mark"));
        rest
    });
    let text = match std::str::from_utf8(text_bytes) {
        Ok(text) => text,
        Err(err) => {
            let line = text_bytes[..err.valid_up_to()]
                .split(|&byte| byte == b'\n')
                .count();
            out.push(breach(path, line, ENCODING, "invalid UTF-8"));
            return out;
        }
    };
    out.extend(lone_carriage_return(path, text));
    out.extend(mixed_line_endings(path, text));
    let ext = extension(path);
    if path.rsplit('/').next() == Some("Cargo.toml") {
        check_manifest(path, text, &mut out);
    }
    if rules.length_extensions.contains(&ext) {
        out.extend(file_length(path, text));
    }
    match ext {
        "rs" => check_rust(path, text, rules, &mut out),
        "slint" => {
            let kinds = classify(text, Syntax::Slint);
            let prose = wording_prose(text, &kinds);
            out.extend(wording(path, text, &prose));
            out.extend(spelling(path, text, &spelling_prose(text, &kinds)));
        }
        "wgsl" => {
            out.extend(wgsl_function_length(path, text));
            out.extend(spelling(path, text, text));
        }
        "md" => {
            out.extend(wording(path, text, text));
            out.extend(spelling(path, text, text));
        }
        _ => out.extend(spelling(path, text, text)),
    }
    out
}

/// The identifiers and keywords in the code of a `.rs` or `.slint` file, as `(line, word)`.
///
/// Comments and the text of string and character literals are not code, so a word that only
/// appears there is not returned. Any other extension gives an empty list. For a rule that
/// forbids a name in code, such as a renamed field.
#[must_use]
pub fn code_identifiers(path: &str, text: &str) -> Vec<(usize, String)> {
    let syntax = match extension(path) {
        "rs" => Syntax::Rust,
        "slint" => Syntax::Slint,
        _ => return Vec::new(),
    };
    let kinds = classify(text, syntax);
    let code = masked(text, &kinds, |kind| kind == Kind::Code);
    let mut out = Vec::new();
    for (index, line) in code.split('\n').enumerate() {
        let bytes = line.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if is_word_byte(bytes[at]) {
                let start = at;
                while at < bytes.len() && is_word_byte(bytes[at]) {
                    at += 1;
                }
                if !bytes[start].is_ascii_digit() {
                    out.push((index + 1, line[start..at].to_owned()));
                }
            } else {
                at += 1;
            }
        }
    }
    out
}

/// The code of a `.rs` or `.slint` file, comments and literal texts blanked.
///
/// Every comment and the text of every string and character literal is replaced by spaces; the
/// lines stay the lines of `text`. Any other extension gives an empty string. For a rule that
/// looks at the shape of code (a path, an attribute) where [`code_identifiers`] gives too little.
#[must_use]
pub fn code_view(path: &str, text: &str) -> String {
    let syntax = match extension(path) {
        "rs" => Syntax::Rust,
        "slint" => Syntax::Slint,
        _ => return String::new(),
    };
    let kinds = classify(text, syntax);
    masked(text, &kinds, |kind| kind == Kind::Code)
}

fn check_rust(path: &str, text: &str, rules: &Rules<'_>, out: &mut Vec<Breach>) {
    let kinds = classify(text, Syntax::Rust);
    let code = masked(text, &kinds, |kind| kind == Kind::Code);
    for (first, last) in lint_attribute_lines(&code) {
        let attribute = lines_text(text, first, last);
        out.push(breach(path, first, LINT_ATTRIBUTE, &attribute));
    }
    if rules.thread_spawn {
        for line in spawn_lines(&code) {
            out.push(breach(path, line, THREAD_SPAWN, line_text(text, line)));
        }
    }
    if rules.path_attribute {
        for (first, last) in path_attribute_lines(&code) {
            let attribute = lines_text(text, first, last);
            out.push(breach(path, first, PATH_ATTRIBUTE, &attribute));
        }
    }
    out.extend(wording(path, text, &wording_prose(text, &kinds)));
    out.extend(spelling(path, text, &spelling_prose(text, &kinds)));
}

fn wording_prose(text: &str, kinds: &[Kind]) -> String {
    doc_prose(text, kinds).chars().zip(literal_prose(text, kinds).chars())
        .map(|(doc, literal)| if literal == CODE_GAP { doc } else { literal })
        .collect()
}

/// Only line-doc prose, with inline code and link targets blanked.
pub fn doc_prose(text: &str, kinds: &[Kind]) -> String {
    let comments = masked(text, kinds, |kind| kind == Kind::Comment);
    let docs: Vec<String> = comments
        .split('\n')
        .map(|line| {
            if is_doc_comment_line(line) {
                let marker = if line.trim_start().starts_with("//!") {
                    "//!"
                } else {
                    "///"
                };
                line.replacen(marker, "   ", 1)
            } else {
                " ".repeat(line.chars().count())
            }
        })
        .collect();
    let docs = without_code_spans(&docs.join("\n"));
    text.char_indices()
        .zip(docs.chars())
        .map(|((at, ch), doc)| match (ch, kinds[at]) {
            ('\n', _) => '\n',
            (_, Kind::Comment) => doc,
            _ => CODE_GAP,
        })
        .collect()
}

pub fn literal_prose(text: &str, kinds: &[Kind]) -> String {
    text.char_indices()
        .map(|(at, ch)| if ch == '\n' || kinds[at] == Kind::Text { ch } else { CODE_GAP })
        .collect()
}

/// What stands for code between two literals in the prose of the wording rule: not white
/// space, so that two neighbouring strings never read as one phrase.
const CODE_GAP: char = '\u{1}';

/// True for a line whose comment text starts as a doc comment (`///` but not `////`, or `//!`).
fn is_doc_comment_line(masked_line: &str) -> bool {
    let line = masked_line.trim_start();
    (line.starts_with("///") && !line.starts_with("////")) || line.starts_with("//!")
}

/// The rules of a manifest: the lints table, and the wording of the package description. A
/// manifest that cannot be read is a breach, so neither passes unchecked.
fn check_manifest(path: &str, text: &str, out: &mut Vec<Breach>) {
    match settings(text) {
        Ok(settings) => {
            out.extend(lints_table(path, &settings));
            out.extend(wording(path, text, &descriptions(text, &settings)));
        }
        Err(line) => out.push(breach(path, line, LINTS_TABLE, "unreadable manifest")),
    }
}

/// The content of the package description strings (`package.description` and
/// `workspace.package.description`, the text a package registry shows), every other character
/// blanked; the lines stay the lines of `text`. The backslash that ends a line of a multiline
/// basic string is blanked too, so a phrase wrapped with it reads as one.
fn descriptions(text: &str, settings: &[Setting]) -> String {
    let spans: Vec<_> = settings
        .iter()
        .filter(|setting| {
            setting.path == ["package", "description"]
                || setting.path == ["workspace", "package", "description"]
        })
        .filter_map(|setting| match &setting.value {
            Value::Text(span) => Some(span.clone()),
            Value::True | Value::Other => None,
        })
        .collect();
    text.char_indices()
        .map(|(at, ch)| {
            let continuation =
                ch == '\\' && text[at + 1..].trim_start_matches('\r').starts_with('\n');
            let kept = spans.iter().any(|span| span.contains(&at)) && !continuation;
            if ch == '\n' || kept { ch } else { ' ' }
        })
        .collect()
}

/// The text the spelling rule looks at in a `.rs` or `.slint` file: the comments, without
/// their inline code spans and intra-doc link targets, and the full text of the string and
/// character literals. Everything else is blanked; the lines stay the lines of `text`.
pub fn spelling_prose(text: &str, kinds: &[Kind]) -> String {
    let comments = without_code_spans(&masked(text, kinds, |kind| kind == Kind::Comment));
    let strings = masked(text, kinds, |kind| kind == Kind::Text);
    comments
        .chars()
        .zip(strings.chars())
        .map(|(comment, string)| if comment == ' ' { string } else { comment })
        .collect()
}

/// Blanks, inside comment text, every inline code span and every intra-doc link target: they
/// name code, which keeps its own spelling.
///
/// A span runs from a backtick to the next backtick on the same line, both included; a link
/// target runs from `](` to the next `)` on the same line. Blanked characters become spaces,
/// so the char count and the lines stay.
pub fn without_code_spans(comment_text: &str) -> String {
    comment_text
        .split('\n')
        .map(blank_code_spans)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Keeps Markdown prose and its line numbers, leaving out fenced code and HTML comments.
pub fn markdown_prose(text: &str) -> String {
    let mut out = String::new();
    let mut fence = None;
    let mut in_comment = false;
    for line in text.split_inclusive('\n') {
        let marker = line.trim_start();
        let boundary = fence_marker(marker);
        if let Some((ch, width)) = fence {
            if boundary.is_some_and(|(next, count)| next == ch && count >= width
                && marker[count..].trim().is_empty())
            {
                fence = None;
            }
        } else if !in_comment && boundary.is_some() {
            fence = boundary;
        } else {
            html_prose(line.trim_end_matches('\n'), &mut in_comment, &mut out);
        }
        if line.ends_with('\n') {
            out.push('\n');
        }
    }
    without_code_spans(&out)
}

fn fence_marker(text: &str) -> Option<(char, usize)> {
    let first = text.chars().next()?;
    if !matches!(first, '`' | '~') {
        return None;
    }
    let count = text.chars().take_while(|&ch| ch == first).count();
    (count >= 3).then_some((first, count))
}

fn html_prose(mut line: &str, in_comment: &mut bool, out: &mut String) {
    while !line.is_empty() {
        if *in_comment {
            let Some((_, rest)) = line.split_once("-->") else {
                break;
            };
            *in_comment = false;
            line = rest;
        } else if let Some((prose, rest)) = line.split_once("<!--") {
            out.push_str(prose);
            out.push(' ');
            line = rest;
            *in_comment = true;
        } else {
            out.push_str(line);
            break;
        }
    }
}

fn blank_code_spans(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = chars.clone();
    let mut at = 0;
    while at < chars.len() {
        let close = match chars[at] {
            '`' => position_from(&chars, at + 1, '`'),
            ']' if chars.get(at + 1) == Some(&'(') => position_from(&chars, at + 2, ')'),
            _ => None,
        };
        if let Some(end) = close {
            out[at..=end].fill(' ');
            at = end + 1;
        } else {
            at += 1;
        }
    }
    out.into_iter().collect()
}

fn position_from(chars: &[char], from: usize, target: char) -> Option<usize> {
    chars
        .get(from..)?
        .iter()
        .position(|&ch| ch == target)
        .map(|offset| from + offset)
}

pub fn line_text(text: &str, line: usize) -> &str {
    text.split('\n').nth(line - 1).unwrap_or("").trim()
}

/// The lines `first..=last` (1-based) of `text`, each trimmed, joined by one space. A one-line
/// attribute keeps its text; a multi-line one reads as one line, so the breach text names the
/// lint (`allow(` or `expect(`) wherever it stands in the attribute.
fn lines_text(text: &str, first: usize, last: usize) -> String {
    text.split('\n')
        .skip(first - 1)
        .take(last - first + 1)
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}

fn line_of(view: &str, offset: usize) -> usize {
    view.as_bytes()[..offset]
        .split(|&byte| byte == b'\n')
        .count()
}

/// The first carriage return that no line feed follows (a classic-Mac line end or a stray CR).
fn lone_carriage_return(path: &str, text: &str) -> Option<Breach> {
    let bytes = text.as_bytes();
    let mut line = 1;
    for (at, &byte) in bytes.iter().enumerate() {
        match byte {
            b'\n' => line += 1,
            b'\r' if bytes.get(at + 1) != Some(&b'\n') => {
                return Some(breach(
                    path,
                    line,
                    ENCODING,
                    "lone carriage return (CR without LF)",
                ));
            }
            _ => {}
        }
    }
    None
}

/// A package manifest whose root does not set `lints.workspace = true` (in a `[lints]` table or
/// as a dotted key). A manifest without a `package` table (a virtual workspace) is exempt.
fn lints_table(path: &str, settings: &[Setting]) -> Option<Breach> {
    let line = settings
        .iter()
        .find(|setting| setting.path.first().is_some_and(|part| part == "package"))?
        .line;
    let inherits = settings
        .iter()
        .any(|setting| setting.path == ["lints", "workspace"] && setting.value == Value::True);
    (!inherits).then(|| breach(path, line, LINTS_TABLE, "no [lints] workspace = true"))
}

fn mixed_line_endings(path: &str, text: &str) -> Option<Breach> {
    let mut first: Option<bool> = None;
    for (index, segment) in text.split_inclusive('\n').enumerate() {
        let Some(body) = segment.strip_suffix('\n') else {
            continue;
        };
        let crlf = body.ends_with('\r');
        match first {
            None => first = Some(crlf),
            Some(style) if style != crlf => {
                return Some(breach(
                    path,
                    index + 1,
                    ENCODING,
                    "mixed line endings (CRLF and LF)",
                ));
            }
            Some(_) => {}
        }
    }
    None
}

fn file_length(path: &str, text: &str) -> Option<Breach> {
    let lines = text.lines().count();
    (lines > MAX_FILE_LINES).then(|| {
        breach(
            path,
            MAX_FILE_LINES + 1,
            FILE_LENGTH,
            &format!("{lines} lines (limit {MAX_FILE_LINES})"),
        )
    })
}

/// One breach per line of `prose` that contains the forbidden spelling. `prose` has the lines
/// of `text`, with the parts the rule does not look at blanked out. Each breach carries the
/// words of its line that hold the spelling, as written ([`Breach::words`]).
fn spelling(path: &str, text: &str, prose: &str) -> Vec<Breach> {
    text.split('\n')
        .zip(prose.split('\n'))
        .enumerate()
        .filter_map(|(index, (line, seen))| {
            let words = spelled_words(line, seen);
            (!words.is_empty()).then(|| Breach {
                words,
                ..breach(path, index + 1, SPELLING, line.trim())
            })
        })
        .collect()
}

/// The white-space-separated words of `line` in which the prose `seen` (the same line, char
/// for char) holds the forbidden spelling, each once.
fn spelled_words(line: &str, seen: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let seen = seen.to_ascii_lowercase();
    let mut words = BTreeSet::new();
    for (byte, _) in seen.match_indices(FORBIDDEN_SPELLING) {
        let at = seen[..byte].chars().count();
        let start = chars[..at]
            .iter()
            .rposition(|ch| ch.is_whitespace())
            .map_or(0, |space| space + 1);
        let end = chars[at..]
            .iter()
            .position(|ch| ch.is_whitespace())
            .map_or(chars.len(), |space| at + space);
        words.insert(chars[start..end].iter().collect::<String>());
    }
    words.into_iter().collect()
}

/// One breach per source line on which a forbidden word (whole word) or stem (word start)
/// begins. The match runs on the whole text with white space and hyphens collapsed to one
/// space, so a phrase wrapped over a line break is found on the line where it starts. Each
/// breach carries the forbidden forms found on its line ([`Breach::words`]).
pub fn wording(path: &str, text: &str, prose: &str) -> Vec<Breach> {
    let (flat, lines) = flattened(prose);
    let mut hits: BTreeMap<usize, BTreeSet<&str>> = BTreeMap::new();
    let words = FORBIDDEN_WORDS.iter().map(|word| (*word, true));
    let stems = FORBIDDEN_STEMS.iter().map(|stem| (*stem, false));
    for (term, whole_end) in words.chain(stems) {
        for at in match_starts(&flat, term, whole_end) {
            hits.entry(lines[at])
                .or_default()
                .insert(word_form(&flat, at, at + term.len()));
        }
    }
    hits.into_iter()
        .map(|(line, forms)| Breach {
            words: forms.into_iter().map(str::to_owned).collect(),
            ..breach(path, line, WORDING, line_text(text, line))
        })
        .collect()
}

/// The match `start..end` of `flat`, extended to the end of its last word: `fluoresc` found in
/// `fluorescent` is the form `fluorescent`.
fn word_form(flat: &str, start: usize, mut end: usize) -> &str {
    while flat.as_bytes().get(end).copied().is_some_and(is_word_byte) {
        end += 1;
    }
    &flat[start..end]
}

/// The lower-cased text in which every run of white space and hyphens is one space, and for
/// every byte of it the one-based line of the source character it came from.
pub fn flattened(prose: &str) -> (String, Vec<usize>) {
    let mut flat = String::with_capacity(prose.len());
    let mut lines = Vec::with_capacity(prose.len());
    let mut line = 1;
    let mut gap = false;
    for ch in prose.chars() {
        let ch = ch.to_ascii_lowercase();
        if ch.is_ascii_whitespace() || ch == '-' {
            if !gap {
                flat.push(' ');
                lines.push(line);
            }
            gap = true;
        } else {
            flat.push(ch);
            lines.extend(std::iter::repeat_n(line, ch.len_utf8()));
            gap = false;
        }
        if ch == '\n' {
            line += 1;
        }
    }
    (flat, lines)
}

/// The offsets in `flat` where `pat` starts at a word start; with `whole_end` it must also
/// end at a word end.
pub fn match_starts<'a>(
    flat: &'a str,
    pat: &'a str,
    whole_end: bool,
) -> impl Iterator<Item = usize> + 'a {
    let bytes = flat.as_bytes();
    flat.match_indices(pat).filter_map(move |(start, _)| {
        let end = start + pat.len();
        let before = start == 0 || !is_word_byte(bytes[start - 1]);
        let after = !whole_end || end >= bytes.len() || !is_word_byte(bytes[end]);
        (before && after).then_some(start)
    })
}

/// The attributes (`#[..]`, `#![..]`) in `code` that name `allow` or `expect`, at any depth
/// (also inside `cfg_attr`) and across lines, as `(first line, last line)` of the span from
/// the hash sign to its matching bracket. `code` has strings and comments blanked.
fn lint_attribute_lines(code: &str) -> Vec<(usize, usize)> {
    let bytes = code.as_bytes();
    let mut lines = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'#'
            && let Some(close) = attribute_close(bytes, at)
        {
            if names_lint(&bytes[at..close]) {
                lines.push((line_of(code, at), line_of(code, close - 1)));
            }
            at = close;
        } else {
            at += 1;
        }
    }
    lines
}

pub fn skip_space(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

/// The end (exclusive) of the attribute that starts with the hash sign at `at`.
pub fn attribute_close(bytes: &[u8], at: usize) -> Option<usize> {
    let mut pos = skip_space(bytes, at + 1);
    if bytes.get(pos) == Some(&b'!') {
        pos = skip_space(bytes, pos + 1);
    }
    if bytes.get(pos) != Some(&b'[') {
        return None;
    }
    let mut depth = 0_usize;
    for (offset, &byte) in bytes[pos..].iter().enumerate() {
        match byte {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(pos + offset + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether the attribute silences a lint: it calls `allow(..)` or `expect(..)`, or it is a
/// `cfg` / `cfg_attr` that names `clippy` as a predicate (`clippy::name` is a lint path, not a
/// predicate).
fn names_lint(attribute: &[u8]) -> bool {
    let words = attribute_words(attribute);
    let silences = words.iter().any(|word| {
        let call = attribute.get(skip_space(attribute, word.end)) == Some(&b'(');
        call && (&attribute[word.clone()] == b"allow" || &attribute[word.clone()] == b"expect")
    });
    let is_cfg = words
        .first()
        .is_some_and(|word| matches!(&attribute[word.clone()], b"cfg" | b"cfg_attr"));
    let cfg_clippy = is_cfg
        && words.iter().any(|word| {
            let path = attribute[skip_space(attribute, word.end)..].starts_with(b"::");
            &attribute[word.clone()] == b"clippy" && !path
        });
    silences || cfg_clippy
}

/// The byte ranges of the words (`[A-Za-z0-9_]` runs) of `attribute`.
pub fn attribute_words(attribute: &[u8]) -> Vec<std::ops::Range<usize>> {
    let mut words = Vec::new();
    let mut at = 0;
    while at < attribute.len() {
        if is_word_byte(attribute[at]) {
            let start = at;
            while at < attribute.len() && is_word_byte(attribute[at]) {
                at += 1;
            }
            words.push(start..at);
        } else {
            at += 1;
        }
    }
    words
}

/// The lines of `code` (strings and comments blanked) that call `thread::spawn`.
fn spawn_lines(code: &str) -> Vec<usize> {
    let bytes = code.as_bytes();
    let mut lines = Vec::new();
    let mut from = 0;
    while let Some(found) = code[from..].find(SPAWN_CALL) {
        let start = from + found;
        let end = start + SPAWN_CALL.len();
        let before = start == 0 || !is_word_byte(bytes[start - 1]);
        let after = end >= bytes.len() || !is_word_byte(bytes[end]);
        if before && after {
            lines.push(line_of(code, start));
        }
        from = end;
    }
    lines.dedup();
    lines
}
