//! Helpers of the doc facts test: read a text file of the crate, find a pattern in it and
//! read a name or a value from the text next to it.
//!
//! A row that names a pattern the text does not contain fails with the file and the pattern.

use std::path::{Path, PathBuf};

/// The root of the `pleochroma-formats` crate.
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
        Self::from_text(rel, &raw)
    }

    /// The same reading of a text held in memory, so a test can show that a changed text is
    /// noticed.
    pub fn from_text(rel: &str, raw: &str) -> Self {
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

    /// The `///` doc lines directly above the first line that contains `item`, skipping
    /// attribute lines, with `///` stripped and joined by one space. Fails when the item is
    /// not found or has no doc line.
    pub fn doc_block_above(&self, item: &str) -> String {
        self.block_above(item, "///")
    }

    /// The `#` comment lines directly above the first line that contains `item`, with `#`
    /// stripped and joined by one space. Fails when the item is not found or has no comment.
    pub fn hash_comment_above(&self, item: &str) -> String {
        self.block_above(item, "#")
    }

    fn block_above(&self, item: &str, marker: &str) -> String {
        let lines: Vec<&str> = self.text.lines().collect();
        let Some(at) = lines.iter().position(|line| line.contains(item)) else {
            panic!("doc facts: {} has no line with {item:?}", self.name);
        };
        let mut block = Vec::new();
        for line in lines[..at].iter().rev().map(|line| line.trim()) {
            if let Some(rest) = line.strip_prefix(marker)
                && (marker != "#" || !rest.starts_with('['))
            {
                block.push(rest.trim());
            } else if !(marker == "///" && line.starts_with("#[")) {
                break;
            }
        }
        assert!(
            !block.is_empty(),
            "doc facts: {} has no {marker} lines above {item:?}",
            self.name
        );
        block.reverse();
        block
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The leading `//!` lines of the file, stripped and joined by one space.
    pub fn head_doc(&self) -> String {
        let lines: Vec<&str> = self
            .text
            .lines()
            .map(str::trim)
            .take_while(|line| line.starts_with("//!"))
            .map(|line| line["//!".len()..].trim())
            .collect();
        assert!(
            !lines.is_empty(),
            "doc facts: {} has no `//!` head",
            self.name
        );
        lines
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The collapsed text after the first `pattern`; fails when there is none.
    pub fn after(&self, pattern: &str) -> &str {
        match self.flat.split_once(pattern) {
            Some((_, rest)) => rest,
            None => panic!("doc facts: {} does not contain {pattern:?}", self.name),
        }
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

/// The texts between pairs of backticks, in order.
pub fn backticked(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// The text of every `.rs` file under `dir` (relative to the crate root), as one string each.
pub fn rust_sources(dir: &str) -> Vec<String> {
    let mut found = Vec::new();
    collect(&crate_root().join(dir), &mut found);
    found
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
