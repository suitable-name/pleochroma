//! Helpers of the doc facts test: read a text file of the crate, find a pattern in it and
//! read a value or a name from the text next to it.
//!
//! A row that names a pattern the text does not contain fails with the file and the pattern, so
//! a sentence that is reworded or removed cannot leave a row passing on nothing.

use std::path::{Path, PathBuf};

/// The root of the `pleochroma` crate.
pub fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A text file of the crate: its text with `\n` line ends, and the same text with every run of
/// white space collapsed to one space (so a pattern can span a wrapped line).
pub struct Doc {
    name: String,
    text: String,
    flat: String,
}

impl Doc {
    /// Reads `rel`, a path relative to the crate root.
    pub fn open(rel: &str) -> Self {
        let path = crate_root().join(rel);
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("doc facts: cannot read {rel}: {error}"));
        let text = raw.replace("\r\n", "\n");
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Self {
            name: rel.to_owned(),
            text,
            flat,
        }
    }

    /// The text with `\n` line ends.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the collapsed text contains `pattern`.
    pub fn contains(&self, pattern: &str) -> bool {
        self.flat.contains(pattern)
    }

    /// Fails unless the collapsed text contains `pattern`.
    pub fn require(&self, pattern: &str) {
        assert!(
            self.contains(pattern),
            "doc facts: {} does not contain {pattern:?}",
            self.name
        );
    }

    /// The collapsed text after the first `pattern`; fails when there is none.
    pub fn after(&self, pattern: &str) -> &str {
        match self.flat.split_once(pattern) {
            Some((_, rest)) => rest,
            None => panic!("doc facts: {} does not contain {pattern:?}", self.name),
        }
    }

    /// The collapsed text before the first `pattern`; fails when there is none.
    pub fn before(&self, pattern: &str) -> &str {
        match self.flat.split_once(pattern) {
            Some((head, _)) => head,
            None => panic!("doc facts: {} does not contain {pattern:?}", self.name),
        }
    }

    /// The whole number that starts right after the first `pattern`.
    pub fn uint_after(&self, pattern: &str) -> u64 {
        leading_uint(self.after(pattern))
            .unwrap_or_else(|| panic!("doc facts: no number after {pattern:?} in {}", self.name))
    }

    /// The whole number that ends right before the first `pattern`.
    pub fn uint_before(&self, pattern: &str) -> u64 {
        trailing_uint(self.before(pattern))
            .unwrap_or_else(|| panic!("doc facts: no number before {pattern:?} in {}", self.name))
    }

    /// The collapsed text between the first `start` and the next `end` after it.
    pub fn between(&self, start: &str, end: &str) -> &str {
        match self.after(start).split_once(end) {
            Some((inner, _)) => inner,
            None => panic!(
                "doc facts: {} has {start:?} but no {end:?} after it",
                self.name
            ),
        }
    }
}

/// The digits at the start of `text` (after white space) as a number.
pub fn leading_uint(text: &str) -> Option<u64> {
    let digits: String = text
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// The digits at the end of `text` (before trailing white space) as a number.
pub fn trailing_uint(text: &str) -> Option<u64> {
    let mut digits: Vec<char> = text
        .trim_end()
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.reverse();
    digits.into_iter().collect::<String>().parse().ok()
}

/// Every number in `text`, in order (`615, 545 and 465 nm` gives `[615.0, 545.0, 465.0]`).
pub fn numbers(text: &str) -> Vec<f64> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|token| token.parse::<f64>().ok())
        .collect()
}

/// The number a small English number word names (`"six"` gives 6); fails on any other word.
pub fn number_word(word: &str) -> u64 {
    const WORDS: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    let index = WORDS
        .iter()
        .position(|candidate| *candidate == word)
        .unwrap_or_else(|| panic!("doc facts: {word:?} is not a small number word"));
    u64::try_from(index).expect("a small index")
}

/// The texts between pairs of backticks, in order.
pub fn backticked(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// The value text of `const NAME ...` in the source file `rel`: what stands between `=` and `;`.
pub fn source_const(rel: &str, name: &str) -> String {
    let source = Doc::open(rel);
    let rest = source.after(&format!("const {name}"));
    let (_, value) = rest
        .split_once('=')
        .unwrap_or_else(|| panic!("doc facts: const {name} in {rel} has no value"));
    let (value, _) = value
        .split_once(';')
        .unwrap_or_else(|| panic!("doc facts: const {name} in {rel} has no end"));
    value.trim().to_owned()
}

/// The first number of [`source_const`].
pub fn source_number(rel: &str, name: &str) -> f64 {
    numbers(&source_const(rel, name))
        .first()
        .copied()
        .unwrap_or_else(|| panic!("doc facts: const {name} in {rel} holds no number"))
}

/// Fails unless the whole number `stated` by a text is the number `code` of the code.
pub fn assert_same(what: &str, stated: u64, code: f64) {
    assert_eq!(
        stated.to_string(),
        format!("{code}"),
        "{what}: the text and the code differ"
    );
}

/// The text of every `.rs` file under `dir` (relative to the crate root), as one string each.
fn rust_sources(dir: &str) -> Vec<String> {
    let mut found = Vec::new();
    collect(&crate_root().join(dir), &mut found);
    found
}

/// Fails unless every name of `names` stands as a string literal (`"NAME"`) in the sources or the
/// examples of the crate; a name that only a comment or a doc line mentions does not count.
pub fn assert_names_are_string_literals(names: &[String], doc: &str) {
    let mut code = rust_sources("src");
    code.extend(rust_sources("examples"));
    for name in names {
        let literal = format!("\"{name}\"");
        assert!(
            code.iter().any(|text| text.contains(&literal)),
            "{name} is named by {doc} and no source holds it as a string literal"
        );
    }
}

fn collect(dir: &Path, found: &mut Vec<String>) {
    let entries = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("doc facts: cannot list {}: {error}", dir.display()));
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            found.push(text);
        }
    }
}

/// The parsed `Cargo.toml` of the crate.
pub fn manifest() -> toml::Table {
    let text = Doc::open("Cargo.toml");
    toml::from_str(text.text()).expect("the manifest parses")
}

/// Every `PLEOCHROMA_` environment variable name in `text` (`PLEOCHROMA_STAGED=0` gives
/// `PLEOCHROMA_STAGED`), without duplicates.
pub fn env_names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for part in text.split("PLEOCHROMA_").skip(1) {
        let tail: String = part
            .chars()
            .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
            .collect();
        let name = format!("PLEOCHROMA_{}", tail.trim_end_matches('_'));
        if tail.len() > 1 && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}
