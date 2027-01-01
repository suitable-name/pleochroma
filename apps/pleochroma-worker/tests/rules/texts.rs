//! Rules about sentences.
//!
//! - `TEST_DOC_PROTOCOL`: a doc comment (`///`, `//!`) in test code says what a test checks;
//!   it never names a protocol by number (the word followed by digits, with or without a `v`
//!   or a dash). The number changes with every wire change and the sentence goes stale. Test
//!   code is a test file as a whole or the inline `#[cfg(test)]` module of a file.
//! - `SLINT_HISTORY`: the window's `.slint` sources tell no change history (a comment about
//!   what a part was before, what was removed or which lane replaced it).
//! - `HARNESS_PATH`: the window harness `tests/gui_screens/main.rs` names no output folder that it
//!   does not write to.
//!
//! `HARNESS_PATH` and `SLINT_HISTORY` were window checks of the `gui_screens` harness; they need
//! no window.

use std::path::Path;

use pleochroma_rules::{Breach, code_identifiers};

use super::{Sample, assert_samples, breach, is_test_file, test_region_start};

/// A protocol number in the doc comment of a test.
pub const TEST_DOC_PROTOCOL: &str = "TEST_DOC_PROTOCOL";
/// A change-history sentence in a `.slint` file.
pub const SLINT_HISTORY: &str = "SLINT_HISTORY";
/// A stale output folder in the window harness.
pub const HARNESS_PATH: &str = "HARNESS_PATH";
/// Phrases that tell history instead of the present state of a Slint part.
const HISTORY_PHRASES: [&str; 6] = [
    concat!("lane ", "replaces"),
    concat!("was ", "removed"),
    concat!("used ", "to be"),
    concat!("stored as a ", "choice only"),
    concat!("kit lives in ", "one place"),
    concat!("plan ", "§"),
];

/// Whether `line` names a work item of the build process: a lane with a code ("lane S2-Z") or a
/// numbered decision ("decision D5"). A sentence of the window says what the part does, not who
/// wrote it or which decision led to it.
fn names_work_item(line: &str) -> bool {
    let lane_code = after(line, "lane ").any(|rest| {
        let mut chars = rest.chars();
        chars.next().is_some_and(|c| c.is_ascii_uppercase())
            && chars
                .next()
                .is_some_and(|c| c.is_ascii_digit() || c == '-' || c.is_ascii_uppercase())
    });
    lane_code
        || after(line, "decision D").any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// The parts of `line` that follow each occurrence of `word`.
fn after<'a>(line: &'a str, word: &'static str) -> impl Iterator<Item = &'a str> {
    line.match_indices(word)
        .map(move |(at, _)| &line[at + word.len()..])
}

/// Whether `line` tells history: one of the phrases (without regard to case) or a work item.
fn tells_history(line: &str) -> bool {
    let lower = line.to_lowercase();
    HISTORY_PHRASES.iter().any(|phrase| lower.contains(phrase)) || names_work_item(line)
}

/// The output folder the harness once wrote to.
const STALE_HARNESS_PATH: &str = concat!("tmp/", "gui-screens");

/// The window harness file.
const HARNESS_FILE: &str = "tests/gui_screens/main.rs";

/// Whether `line` names a protocol by number: the word, then spaces or dashes, an optional
/// `v`, and a digit.
fn names_protocol_number(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower.match_indices("protocol").any(|(at, word)| {
        let rest = lower[at + word.len()..].trim_start_matches([' ', '-']);
        let rest = rest.strip_prefix('v').unwrap_or(rest);
        rest.starts_with(|c: char| c.is_ascii_digit())
    })
}

/// The doc comment lines of the test code of a `.rs` file that name a protocol number.
pub fn protocol_doc_breaches(path: &str, text: &str) -> Vec<Breach> {
    if !Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
    {
        return Vec::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let from = if is_test_file(path) {
        1
    } else if let Some(start) = test_region_start(&code_identifiers(path, text), &lines) {
        start
    } else {
        return Vec::new();
    };
    lines
        .iter()
        .enumerate()
        .skip(from - 1)
        .filter(|(_, raw)| {
            let line = raw.trim_start();
            (line.starts_with("///") || line.starts_with("//!")) && names_protocol_number(line)
        })
        .map(|(index, raw)| breach(path, index + 1, TEST_DOC_PROTOCOL, raw))
        .collect()
}

/// A line of a `.slint` file that tells change history.
pub fn history_breaches(path: &str, text: &str) -> Vec<Breach> {
    if !Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("slint"))
    {
        return Vec::new();
    }
    text.lines()
        .enumerate()
        .filter(|(_, line)| tells_history(line))
        .map(|(index, line)| breach(path, index + 1, SLINT_HISTORY, line))
        .collect()
}

/// A line of the window harness that names the stale output folder.
pub fn harness_path_breaches(path: &str, text: &str) -> Vec<Breach> {
    if path != HARNESS_FILE {
        return Vec::new();
    }
    text.lines()
        .enumerate()
        .filter(|(_, line)| line.contains(STALE_HARNESS_PATH))
        .map(|(index, line)| breach(path, index + 1, HARNESS_PATH, line))
        .collect()
}

#[test]
fn protocol_doc_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        (
            "tests/a.rs",
            "/// Checks protocol 49 end to end.\nfn t() {}",
        ),
        ("tests/a.rs", "//! The protocol v14 peer."),
        (
            "src/x/tests.rs",
            "    /// Protocol-7 clients refuse it.\n    fn t() {}",
        ),
        ("src/x/tests/b.rs", "/// A HELLO of PROTOCOL  42."),
        ("src/x/store_tests.rs", "/// After the protocol 4x change."),
        (
            "src/a.rs",
            "fn p() {}\n#[cfg(test)]\nmod tests {\n    /// The protocol 38 reply.\n    fn t() {}\n}",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "src/x/tests.rs",
            "/// A HELLO of another protocol version is refused.",
        ),
        ("src/x/tests.rs", "/// The protocol is refused."),
        (
            "src/x/tests.rs",
            "// protocol 49 in a plain comment\nfn t() {}",
        ),
        ("src/x/tests.rs", "fn t() { let s = \"protocol 49\"; }"),
        (
            "src/a.rs",
            "/// The wire is protocol 49 for now.\nfn p() {}",
        ),
        (
            "src/a.rs",
            "/// protocol 49\nfn p() {}\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}",
        ),
        (
            "src/a.rs",
            "#[cfg(test)]\nmod tests;\n/// protocol 49\nfn p() {}",
        ),
        ("docs/a.md", "protocol 49"),
    ];
    assert_samples(
        "protocol doc rule",
        protocol_doc_breaches,
        positives,
        negatives,
    );
}

#[test]
fn history_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        ("ui/a.slint", "// the old bar was removed\nBar {}"),
        ("ui/pages/b.slint", "/* used to be a Rectangle */ Bar {}"),
        ("ui/a.slint", "// the new lane replaces the old one"),
        ("ui/a.slint", "Text { text: \"was removed\"; }"),
        ("ui/a.slint", "// Written by lane S2-Z."),
        ("ui/a.slint", "// Owned by lane GUI-A."),
        ("ui/a.slint", "// See decision D5/D10."),
        ("ui/a.slint", "// As plan §6 says."),
        ("ui/a.slint", "// A page lane replaces its own file."),
        ("ui/a.slint", "/// Stored as a choice only."),
        ("ui/a.slint", "// The kit lives in one place."),
        ("ui/a.slint", "// The old bar Was Removed."),
    ];
    let negatives: &[Sample<'_>] = &[
        ("ui/a.slint", "// the own lane of this computer"),
        ("ui/a.slint", "// the lane that helps another coordinator"),
        ("ui/a.slint", "// a decision about the page"),
        ("ui/a.slint", "// Lane keeping stays on"),
        ("ui/a.slint", "// a bar over the page\nBar {}"),
        ("ui/a.slint", "// removed rows stay out of the list"),
        ("src/a.rs", "// was removed"),
        ("docs/a.md", "used to be"),
    ];
    assert_samples("history rule", history_breaches, positives, negatives);
}

#[test]
fn harness_path_rule_reports_its_samples() {
    let stale = format!("let out = \"{STALE_HARNESS_PATH}\";");
    let positives: &[Sample<'_>] = &[(HARNESS_FILE, stale.as_str())];
    let negatives: &[Sample<'_>] = &[
        (HARNESS_FILE, "let out = \"target/gui-screens\";"),
        ("tests/other.rs", stale.as_str()),
    ];
    assert_samples(
        "harness path rule",
        harness_path_breaches,
        positives,
        negatives,
    );
}
