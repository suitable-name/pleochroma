//! The facts table: one row says "this file has a sentence of this shape, and the value in it is
//! the one the code has".
//!
//! A row is the file, a template and the values the code gives. The template is the sentence with
//! `{}` where a value stands; the test puts the code's values into it and looks for the result in
//! the file (white space is collapsed, so a sentence may wrap, and a lone `#` of a comment is
//! ignored). The text before the first `{}` is the anchor that finds the sentence: a row whose
//! anchor finds nothing fails, so a fact cannot silently leave the test, and every place the anchor
//! occurs must carry the code's values.

use super::tree::Doc;

/// One documented fact.
pub struct Fact {
    pub file: &'static str,
    pub template: &'static str,
    pub values: Vec<String>,
}

/// Builds a row.
pub const fn row(file: &'static str, template: &'static str, values: Vec<String>) -> Fact {
    Fact {
        file,
        template,
        values,
    }
}

/// A value as the doc writes it, from anything printable.
pub fn val(value: &impl ToString) -> String {
    value.to_string()
}

/// A number with thousands separators (`1,000,000`). Only the render half's limit rows use it.
#[cfg(feature = "worker")]
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (index, c) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn collapse(text: &str) -> String {
    text.split_whitespace()
        .filter(|word| *word != "#")
        .collect::<Vec<_>>()
        .join(" ")
}

/// The template with the code's values put in.
fn expected(fact: &Fact) -> String {
    let mut out = String::new();
    let mut values = fact.values.iter();
    for (index, piece) in fact.template.split("{}").enumerate() {
        if index > 0 {
            out.push_str(values.next().expect("a value for every placeholder"));
        }
        out.push_str(piece);
    }
    assert!(
        values.next().is_none(),
        "row {:?}: more values than placeholders",
        fact.template
    );
    out
}

/// Checks one row against the documents; the problem as text, or `None`.
pub fn check(fact: &Fact, docs: &[Doc]) -> Option<String> {
    let Some(doc) = docs.iter().find(|doc| doc.rel == fact.file) else {
        return Some(format!(
            "{}: the row {:?} names a file that is not a document of the crate",
            fact.file, fact.template
        ));
    };
    // The template is read the way the document is: a lone `#` (a Markdown heading mark or a
    // comment mark) is dropped from both, so a row may quote a heading as it is written.
    let template = collapse(fact.template);
    let anchor = template.split("{}").next().unwrap_or_default();
    assert!(
        !anchor.trim().is_empty(),
        "row {:?} has no text before its first placeholder",
        fact.template
    );
    let text = collapse(&doc.text);
    let want = collapse(&expected(fact));
    let mut seen = 0;
    let mut wrong = Vec::new();
    for (at, _) in text.match_indices(anchor) {
        seen += 1;
        if !text[at..].starts_with(&want) {
            let shown: String = text[at..].chars().take(want.chars().count() + 24).collect();
            wrong.push(shown);
        }
    }
    if seen == 0 {
        return Some(format!(
            "{}: no sentence starts like {anchor:?} (the row expects {want:?})",
            fact.file
        ));
    }
    if wrong.is_empty() {
        None
    } else {
        Some(format!(
            "{}: the code says {want:?}, the doc says {:?}",
            fact.file, wrong
        ))
    }
}

/// A row may quote a Markdown heading with its `#`, and a sentence that wraps across `#`
/// comment lines still matches; a wrong value is still caught.
#[test]
fn a_row_quoting_a_heading_or_a_comment_matches_like_the_document_reads() {
    let doc = Doc {
        rel: "docs/protocol.md".to_owned(),
        path: std::path::PathBuf::new(),
        text: "# the reference (protocol 49)\n\n#   listens on every\n#   interface (7878)\n"
            .to_owned(),
    };
    let docs = [doc];
    let heading = |value: &str| {
        row(
            "docs/protocol.md",
            "# the reference (protocol {})",
            vec![value.to_owned()],
        )
    };
    assert_eq!(check(&heading("49"), &docs), None);
    assert!(check(&heading("48"), &docs).is_some());
    let comment = row(
        "docs/protocol.md",
        "listens on every interface ({})",
        vec!["7878".to_owned()],
    );
    assert_eq!(check(&comment, &docs), None);
}
