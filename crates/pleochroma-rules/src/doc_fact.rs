//! A fact row compares the values stated in a document with the values supplied by code.
//! Integration test targets can put rows in one module per area.

use std::collections::BTreeSet;

use crate::source_text::flat;

/// How the stated values relate to the code values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rel {
    /// The two lists are equal, in order.
    Equal,
    /// Every stated value is one of the code values.
    AllIn,
}

/// One row: what a text states and what the code has.
pub struct Fact {
    /// The name of the row, for the failure message.
    pub row: &'static str,
    /// The text file the row reads, as the failure message names it.
    pub file: &'static str,
    /// The values the text states; empty when the pattern found nothing, which fails the row.
    pub stated: Vec<String>,
    /// How `stated` is compared with `code`.
    pub rel: Rel,
    /// The values the code has.
    pub code: Vec<String>,
}

/// The problems of the rows, one line each, or `Ok` when every row holds.
///
/// # Errors
///
/// The joined problems: a row whose pattern found nothing, whose code side is empty, or whose
/// values differ.
pub fn try_check_facts(facts: &[Fact]) -> Result<(), String> {
    let mut problems = Vec::new();
    for fact in facts {
        let name = format!("{} ({})", fact.row, fact.file);
        if fact.stated.is_empty() {
            problems.push(format!("{name}: the pattern found nothing in the text"));
        } else if fact.code.is_empty() {
            problems.push(format!("{name}: the code side of the row is empty"));
        } else {
            let holds = match fact.rel {
                Rel::Equal => fact.stated == fact.code,
                Rel::AllIn => fact.stated.iter().all(|value| fact.code.contains(value)),
            };
            if !holds {
                problems.push(format!(
                    "{name}: the text states {:?}, the code has {:?}",
                    fact.stated, fact.code
                ));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Fails with every problem of [`try_check_facts`].
///
/// # Panics
///
/// When a row fails.
pub fn check_facts(facts: &[Fact]) {
    let result = try_check_facts(facts);
    assert!(
        result.is_ok(),
        "doc facts differ from the code:\n{}",
        result.err().unwrap_or_default()
    );
}

const fn is_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// The word (letters, digits and `_`) that follows each occurrence of `prefix` in `text`.
#[must_use]
pub fn values_after(text: &str, prefix: &str) -> Vec<String> {
    text.match_indices(prefix)
        .map(|(at, _)| {
            text[at + prefix.len()..]
                .chars()
                .take_while(|ch| is_word(*ch))
                .collect::<String>()
        })
        .filter(|value| !value.is_empty())
        .collect()
}

/// Every whole word of `text` that starts with `prefix` and does not end in `_` (so a pattern
/// such as `migrate_*` is not a name), sorted and without repeats.
#[must_use]
pub fn words_with_prefix(text: &str, prefix: &str) -> Vec<String> {
    let words: BTreeSet<&str> = text
        .split(|ch: char| !is_word(ch))
        .filter(|word| word.starts_with(prefix) && !word.ends_with('_'))
        .collect();
    words.into_iter().map(str::to_owned).collect()
}

/// Every number that follows the word "protocol" in `text`, each of a list joined by slashes.
///
/// Between the word and the number may stand marks (`-`, `*`, a backtick, `:`, `(`), the words
/// "version", "versions", "number" and "is", and a "v" right before the digits. Line breaks
/// count as spaces.
#[must_use]
pub fn protocol_numbers(text: &str) -> Vec<u64> {
    let lower = flat(&text.to_lowercase());
    let mut found = Vec::new();
    for (at, word) in lower.match_indices("protocol") {
        let mut rest = without_fillers(&lower[at + word.len()..]);
        loop {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let Ok(number) = digits.parse::<u64>() else {
                break;
            };
            found.push(number);
            match rest[digits.len()..].strip_prefix('/') {
                Some(more) => rest = more,
                None => break,
            }
        }
    }
    found
}

/// `rest` without the marks and words that may stand before a protocol number.
fn without_fillers(mut rest: &str) -> &str {
    loop {
        let before = rest.len();
        rest = rest.trim_start_matches([' ', '-', '*', '`', ':', '(']);
        for filler in ["versions ", "version ", "number ", "is "] {
            rest = rest.strip_prefix(filler).unwrap_or(rest);
        }
        rest = rest
            .strip_prefix('v')
            .filter(|tail| tail.starts_with(|ch: char| ch.is_ascii_digit()))
            .unwrap_or(rest);
        if rest.len() == before {
            return rest;
        }
    }
}

/// The doc comment lines (without the slashes) right above the first line of `text` that starts
/// with `item` once indented; attributes between the two are skipped.
#[must_use]
pub fn doc_before(text: &str, item: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let Some(at) = lines
        .iter()
        .position(|line| line.trim_start().starts_with(item))
    else {
        return Vec::new();
    };
    let mut doc = Vec::new();
    for line in lines[..at].iter().rev() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("///") {
            doc.push(rest.trim().to_owned());
        } else if !line.starts_with("#[") {
            break;
        }
    }
    doc.reverse();
    doc
}

#[cfg(test)]
mod tests {
    use super::{
        Fact, Rel, check_facts, doc_before, protocol_numbers, try_check_facts, values_after,
        words_with_prefix,
    };

    #[test]
    fn protocol_numbers_are_found_in_every_spelling() {
        assert_eq!(
            protocol_numbers("protocol 38/44 and protocol-44, protocol v7"),
            [38, 44, 44, 7]
        );
        assert_eq!(
            protocol_numbers("the protocol is 48.\nA protocol\n49 peer"),
            [48, 49]
        );
        for text in [
            "The current protocol is **52**.",
            "protocol version 52",
            "Protocol-52",
            "protocol is 52",
            "protocol\nversion\n52",
            "protocol **52**",
            "protocol **version 52**",
            "protocol version is 52",
            "protocol: 52",
            "protocol (v52)",
            "protocol versions 52",
            "protocol number 52",
        ] {
            assert_eq!(protocol_numbers(text), [52], "{text:?}");
        }
        for text in [
            "protocols",
            "a protocol version mismatch",
            "protocol buffers",
            "protocol via TLS",
            "protocol 99999999999999999999999",
            "",
            "protocol",
        ] {
            assert_eq!(protocol_numbers(text), [] as [u64; 0], "{text:?}");
        }
    }

    #[test]
    fn a_row_whose_pattern_finds_nothing_fails() {
        let facts = [
            Fact {
                row: "no such text",
                file: "sample",
                stated: values_after("nothing is stated here", "version "),
                rel: Rel::Equal,
                code: vec!["1".to_owned()],
            },
            Fact {
                row: "no code values",
                file: "sample",
                stated: values_after("version 1", "version "),
                rel: Rel::Equal,
                code: Vec::new(),
            },
        ];
        let problems = try_check_facts(&facts).expect_err("both rows must fail");
        assert_eq!(problems.lines().collect::<Vec<_>>(), [
            "no such text (sample): the pattern found nothing in the text",
            "no code values (sample): the code side of the row is empty",
        ]);
        let failure = std::panic::catch_unwind(|| check_facts(&facts[..1]));
        assert!(failure.err().and_then(|error| error.downcast::<String>().ok())
            .is_some_and(|message| message.starts_with("doc facts differ from the code:")));
    }

    #[test]
    fn a_row_whose_values_differ_fails_and_an_equal_row_holds() {
        let row = |text: &str, rel: Rel| Fact {
            row: "sample",
            file: "sample",
            stated: values_after(text, "version "),
            rel,
            code: vec!["2".to_owned(), "3".to_owned()],
        };
        assert!(try_check_facts(&[row("version 9", Rel::Equal)]).is_err());
        assert!(try_check_facts(&[row("version 2", Rel::Equal)]).is_err());
        assert!(try_check_facts(&[row("version 2, version 3", Rel::Equal)]).is_ok());
        assert!(try_check_facts(&[row("version 3", Rel::AllIn)]).is_ok());
        assert!(try_check_facts(&[row("version 3 and version 4", Rel::AllIn)]).is_err());
    }

    #[test]
    fn the_text_helpers_read_what_they_are_named_for() {
        assert_eq!(
            values_after("a `x_1` and a `y`, then `", "a `"),
            ["x_1", "y"]
        );
        assert_eq!(
            words_with_prefix("`m_b`, `m_a`, `m_*` and m_b", "m_"),
            ["m_a", "m_b"]
        );
        let text = "x\n/// first\n#[derive(Debug)]\n/// second\npub const A: u8 = 1;\n";
        assert_eq!(doc_before(text, "pub const A"), ["first", "second"]);
        assert_eq!(doc_before(text, "pub const B"), Vec::<String>::new());
        assert_eq!(doc_before("pub const A: u8 = 1;\n", "pub const A"), Vec::<String>::new());
        assert_eq!(values_after("version ", "version "), Vec::<String>::new());
    }
}
