//! The units of text a user reads: one message of a Slint or Rust file, and one paragraph,
//! list entry, table row or heading of a manual file.
//!
//! The shared source reader decodes the literals, and this file joins those of one message.

use std::path::Path;

use pleochroma_cut_test_support::markdown::flat;
use pleochroma_rules::SourceText;

/// The units of the file at `path`, each as one flat line.
pub fn units(path: &str, text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n");
    let manual = Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "md");
    if manual {
        manual_units(&text)
    } else {
        code_units(path, &text)
    }
}

/// The literals gathered so far and the code since the last one.
#[derive(Default)]
struct Joiner {
    units: Vec<String>,
    open: Option<String>,
    code: String,
    in_concat: bool,
}

impl Joiner {
    /// Adds a literal to the open message, or opens the next one.
    fn literal(&mut self, text: &str) {
        let code = std::mem::take(&mut self.code);
        self.in_concat &= !code.contains(')');
        let joined = match self.open.take() {
            Some(mut unit) if !splits(&code, self.in_concat) => {
                unit.push_str(glue(&code, self.in_concat));
                unit.push_str(text);
                unit
            }
            previous => {
                self.units.extend(previous.map(|unit| flat(&unit)));
                text.to_owned()
            }
        };
        self.open = Some(joined);
        self.in_concat |= code.trim_end().ends_with("concat!(");
    }

    fn finish(mut self) -> Vec<String> {
        self.units.extend(self.open.map(|unit| flat(&unit)));
        self.units
    }
}

/// Whether the code between two literals ends a message: a statement, block or match arm
/// ends, or a comma stands outside brackets and outside `concat!`.
fn splits(code: &str, in_concat: bool) -> bool {
    if code.contains([';', '{', '}']) || code.contains("=>") {
        return true;
    }
    let mut depth = 0_i32;
    for found in code.chars() {
        match found {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth <= 0 && !in_concat => return true,
            _ => {}
        }
    }
    false
}

/// What stands between two literals of one message: nothing for `concat!` and a plain `+`,
/// `{}` for a value joined in, a space between the two answers of a condition.
fn glue(code: &str, in_concat: bool) -> &'static str {
    if in_concat {
        return "";
    }
    if !code.contains('+') {
        return " ";
    }
    let only_operators = code
        .chars()
        .all(|found| found.is_whitespace() || "+()".contains(found));
    if only_operators {
        ""
    } else if code.contains(['?', ':']) {
        " "
    } else {
        "{}"
    }
}

/// The messages of a Rust or Slint file: the successive outer string literals joined, then each
/// literal inside an interpolation as a unit of its own.
fn code_units(path: &str, text: &str) -> Vec<String> {
    let source = SourceText::new(path, text)
        .unwrap_or_else(|| panic!("{path}: unsupported source"))
        .without_test_items(&["ui-harness"]);
    let mut joiner = Joiner::default();
    let mut nested = Vec::new();
    let mut end = 0;
    for literal in source.literals().into_iter().filter(|literal| !literal.import) {
        if literal.span.start < end {
            nested.push(flat(&literal.text));
            continue;
        }
        joiner.code = source.code_in(end..literal.span.start);
        joiner.literal(&literal.text);
        end = literal.span.end;
    }
    let mut units = joiner.finish();
    units.append(&mut nested);
    units
}

/// Whether the line opens a list entry.
fn opens_entry(line: &str) -> bool {
    let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    line.starts_with("- ")
        || line.starts_with("* ")
        || (number.len() < line.len() && number.starts_with(". "))
}

/// `text` without its HTML comments.
fn without_html_comments(text: &str) -> String {
    let mut parts = text.split("<!--");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str(part.split_once("-->").map_or("", |(_, after)| after));
    }
    out
}

/// The paragraphs, list entries, table rows and headings of a manual file.
fn manual_units(text: &str) -> Vec<String> {
    let mut units = Vec::new();
    let mut open = String::new();
    for line in without_html_comments(text).lines() {
        let line = line.trim_start();
        let alone = line.starts_with('|') || line.starts_with('#');
        let gap = line.is_empty() || line.starts_with("```");
        if (alone || gap || opens_entry(line)) && !open.is_empty() {
            units.push(flat(&open));
            open.clear();
        }
        if alone {
            units.push(flat(line));
        } else if !gap {
            open.push_str(line);
            open.push(' ');
        }
    }
    if !open.is_empty() {
        units.push(flat(&open));
    }
    units
}
