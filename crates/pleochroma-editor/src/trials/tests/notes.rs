//! The trial note limit.

use crate::trials::checked_note;

/// A note that is too long is refused instead of cut; the limit counts characters of the
/// trimmed text.
#[test]
fn a_note_that_is_too_long_is_refused_in_characters() {
    let e = "\u{e9}";
    let refusal = |count: usize| {
        format!("Use a shorter note: a trial note holds 200 characters, this one has {count}.")
    };
    let cases = [
        (String::new(), Ok(String::new())),
        ("   ".to_owned(), Ok(String::new())),
        ("  steeper crown ".to_owned(), Ok("steeper crown".to_owned())),
        (e.repeat(199), Ok(e.repeat(199))),
        (e.repeat(200), Ok(e.repeat(200))),
        (format!("  {}  ", e.repeat(200)), Ok(e.repeat(200))),
        (e.repeat(201), Err(refusal(201))),
        ("a".repeat(231), Err(refusal(231))),
    ];
    for (text, expected) in cases {
        assert_eq!(checked_note(&text), expected, "{text}");
    }
}
