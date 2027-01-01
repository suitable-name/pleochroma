//! The strict reader of `meta.json` accepts the documents the capture
//! writes and refuses malformed ones.

use super::*;

/// A well-formed document with escapes, nesting and numbers reads back as written.
#[test]
fn a_well_formed_document_reads_back_with_escapes_and_written_numbers() {
    let value =
        parse(r#" { "a": [1, -2.5e3, true, null, "x\"y\\z\u00e9\ud83d\ude00"], "b": {} } "#)
            .expect("a well-formed document parses");
    let items = value.get("a").and_then(Json::items).expect("an array");
    assert_eq!(items[0], Json::Number("1".to_owned()));
    assert_eq!(items[1].scalar_text(), Some("-2.5e3"));
    assert_eq!(items[4].scalar_text(), Some("x\"y\\z\u{e9}\u{1f600}"));
    assert_eq!(value.get("b"), Some(&Json::Object(BTreeMap::new())));
}

/// Malformed text, trailing text, duplicate keys, raw control characters, bad escapes and a
/// truncated document are each refused.
#[test]
fn malformed_documents_are_refused() {
    for bad in [
        "",
        "{",
        "{\"a\": 1,}",
        "{\"a\" 1}",
        "{a: 1}",
        "[1 2]",
        "{\"a\": 1} x",
        "{\"a\": 1, \"a\": 2}",
        "\"tab\there\"",
        "\"bad \\q escape\"",
        "\"lone \\ud800\"",
        "01",
        "1.",
        "1e",
        "-",
        "tru",
        "{\"a\": \"unterminated}",
    ] {
        assert!(parse(bad).is_err(), "{bad:?} parses");
    }
    let deep = format!("{}{}", "[".repeat(40), "]".repeat(40));
    assert!(parse(&deep).is_err(), "nesting beyond the limit");
}
