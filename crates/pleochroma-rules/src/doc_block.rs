//! The doc block of a named item, for text pins.
//!
//! A text pin asserts its sentence on the block of its item, so it fails when the item or its
//! text moves. Both functions are pure string functions.

use crate::lexer::{Kind, Syntax, classify, masked};

/// The doc comment that belongs to the item whose declaration line starts with `item`.
///
/// A text pin asserts the sentence on the block of its item, so it fails when the item or its
/// text moves. `item` is the start of the declaration line after its indentation, for example
/// `"pub fn check_file("`. A line inside a comment or a string literal (raw strings and nested
/// block comments included) is no declaration and no doc line.
/// Attribute lines (also a multi-line attribute) between the doc block and the item are
/// skipped; the block is the contiguous run of `///` lines above them (a line that starts with
/// four slashes is an ordinary comment). Its lines are joined
/// with one space and white space is collapsed, so a sentence wrapped over two comment lines
/// is found by `contains`. Returns `None` when no line starts with `item` or the item has no
/// doc block.
///
/// # Panics
///
/// When more than one line starts with `item`: an ambiguous pin must not pick one silently.
#[must_use]
pub fn doc_block(text: &str, item: &str) -> Option<String> {
    let lines = source_lines(text);
    let found: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_as_code && line.text.starts_with(item))
        .map(|(index, _)| index)
        .collect();
    assert!(
        found.len() <= 1,
        "`{item}` is declared {} times: give a longer start",
        found.len()
    );
    let declared = *found.first()?;
    let in_attribute = attribute_lines(&lines);
    let mut at = declared;
    while at > 0 && in_attribute[at - 1] {
        at -= 1;
    }
    let mut first = at;
    while first > 0 && lines[first - 1].is_outer_doc {
        first -= 1;
    }
    if first == at {
        return None;
    }
    let docs: Vec<&str> = lines[first..at].iter().map(|line| line.text).collect();
    Some(flatten(&docs, "///"))
}

/// One line of a Rust source as [`doc_block`] reads it.
struct Line<'a> {
    /// The trimmed text.
    text: &'a str,
    /// The trimmed code, comments and literal texts blanked.
    code: String,
    /// The first character of the line is code.
    starts_as_code: bool,
    /// The line is an outer doc comment: `///` that opens here, not `////`.
    is_outer_doc: bool,
}

fn source_lines(text: &str) -> Vec<Line<'_>> {
    let kinds = classify(text, Syntax::Rust);
    let code = masked(text, &kinds, |kind| kind == Kind::Code);
    let mut start = 0;
    text.split('\n')
        .zip(code.split('\n'))
        .map(|(raw, code)| {
            let first = start + (raw.len() - raw.trim_start().len());
            // A line break inside a comment or a literal means the line continues it.
            let opens = start == 0 || kinds[start - 1] == Kind::Code;
            start += raw.len() + 1;
            let text = raw.trim();
            Line {
                text,
                code: code.trim().to_owned(),
                starts_as_code: kinds.get(first) == Some(&Kind::Code),
                is_outer_doc: opens && text.starts_with("///") && !text.starts_with("////"),
            }
        })
        .collect()
}

/// The leading `//!` block of a file.
///
/// A text pin asserts the sentence on the block of its item, so it fails when the item or its
/// text moves. Blank lines before the block are skipped; a `//!` line with nothing after the
/// marker is a paragraph break and collapses to one space. Returns `None` when the first
/// non-blank line is not a `//!` line.
#[must_use]
pub fn module_doc(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let first = lines.iter().position(|line| !line.is_empty())?;
    let run = lines[first..]
        .iter()
        .take_while(|line| line.starts_with("//!"))
        .count();
    (run > 0).then(|| flatten(&lines[first..first + run], "//!"))
}

/// Joins the lines without their `marker` and collapses white space to single spaces.
fn flatten(lines: &[&str], marker: &str) -> String {
    lines
        .iter()
        .map(|line| line.strip_prefix(marker).unwrap_or(line))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// For each line, whether it belongs to an attribute (`#[..]` or `#![..]`, possibly spread
/// over several lines). Only brackets in code count.
fn attribute_lines(lines: &[Line<'_>]) -> Vec<bool> {
    let mut out = Vec::with_capacity(lines.len());
    let mut depth = 0_i64;
    for line in lines {
        if depth == 0 && !(line.code.starts_with("#[") || line.code.starts_with("#![")) {
            out.push(false);
            continue;
        }
        out.push(true);
        for byte in line.code.bytes() {
            match byte {
                b'[' => depth += 1,
                b']' => depth -= 1,
                _ => {}
            }
        }
        depth = depth.max(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{doc_block, module_doc};

    fn sample() -> String {
        [
            "//! Module text",
            "//! second line.",
            "",
            "/// Old sentence about alpha.",
            "",
            "/// First line of the doc",
            "/// wrapped onto a second line.",
            "#[must_use]",
            "#[cfg_attr(",
            "    test,",
            "    derive(Debug)",
            ")]",
            "pub fn alpha(x: u32) -> u32 { x }",
            "",
            "// pub fn epsilon() is described in a plain comment",
            "pub fn epsilon() {}",
            "",
            "    /// Indented doc.",
            "    fn gamma(&self) {}",
            "",
            "/// Doc of delta one.",
            "fn delta() {}",
            "/// Doc of delta two.",
            "fn delta_two() {}",
            "",
        ]
        .join("\n")
    }

    fn owned(text: &str) -> String {
        text.to_owned()
    }

    /// The block is the comment run directly above the item, found by its name.
    #[test]
    fn the_doc_block_is_the_comment_run_directly_above_the_named_item() {
        let s = sample();
        let alpha = Some(owned("First line of the doc wrapped onto a second line."));
        assert_eq!(doc_block(&s, "pub fn alpha("), alpha);
        assert_eq!(doc_block(&s, "pub fn epsilon("), None);
        assert_eq!(doc_block(&s, "fn gamma("), Some(owned("Indented doc.")));
        assert_eq!(
            doc_block(&s, "fn delta()"),
            Some(owned("Doc of delta one."))
        );
        assert_eq!(
            doc_block(&s, "fn delta_two("),
            Some(owned("Doc of delta two."))
        );
        assert_eq!(doc_block(&s, "fn missing("), None);
        assert!(std::panic::catch_unwind(|| doc_block(&sample(), "fn delta")).is_err());
        assert_eq!(doc_block(&s.replace('\n', "\r\n"), "pub fn alpha("), alpha);
        assert_eq!(module_doc(&s), Some(owned("Module text second line.")));
        assert_eq!(module_doc("fn f() {}\n"), None);
        assert_eq!(
            module_doc("\n\n//! Late start.\nfn f() {}\n"),
            Some(owned("Late start."))
        );
        let moved: Vec<&str> = s.lines().collect();
        let mut moved: Vec<&str> = moved
            .iter()
            .copied()
            .filter(|line| !line.starts_with("/// First line") && !line.contains("/// wrapped"))
            .collect();
        let epsilon = moved
            .iter()
            .position(|line| *line == "pub fn epsilon() {}")
            .expect("epsilon line");
        moved.insert(epsilon, "/// wrapped onto a second line.");
        moved.insert(epsilon, "/// First line of the doc");
        let moved = moved.join("\n");
        assert!(moved.contains("wrapped onto a second line."));
        assert_eq!(doc_block(&moved, "pub fn alpha("), None);
        assert_eq!(doc_block(&moved, "pub fn epsilon("), alpha);
    }

    /// A declaration or doc line inside a raw string or a nested block comment
    /// is none, and a bracket in a string does not stretch an attribute over the next item.
    /// Fails when the lines are read as trimmed text.
    #[test]
    fn decoys_in_literals_and_comments_do_not_redirect_a_pin() {
        let raw = "const DECOY: &str = r#\"\n/// Raw doc.\npub fn target() {}\n\"#;\n";
        let nested = "/* outer /* inner */\n/// Comment doc.\npub fn target() {}\n*/\n";
        let real = "/// Real doc.\n// an ordinary note above is not reached\n/// Own doc.\npub fn target() {}\n";
        for decoy in [raw, nested] {
            assert_eq!(doc_block(decoy, "pub fn target("), None, "{decoy}");
            let both = format!("{decoy}\n{real}");
            assert_eq!(
                doc_block(&both, "pub fn target("),
                Some(owned("Own doc.")),
                "{both}"
            );
            assert_eq!(
                doc_block(&both.replace('\n', "\r\n"), "pub fn target("),
                Some(owned("Own doc."))
            );
        }
        let bracket =
            "/// Neighbour doc.\n#[doc = \"[\"]\nfn neighbour() {}\n\npub fn target() {}\n";
        assert_eq!(doc_block(bracket, "pub fn target("), None);
        assert_eq!(
            doc_block(bracket, "fn neighbour("),
            Some(owned("Neighbour doc."))
        );
        let multi = "/// Kept.\n#[cfg_attr(\n    test,\n    doc = \"]]\"\n)]\npub fn target() {}\n";
        assert_eq!(doc_block(multi, "pub fn target("), Some(owned("Kept.")));
        assert_eq!(
            doc_block("//// Ordinary.\nfn four() {}\n", "fn four("),
            None
        );
        assert_eq!(
            doc_block(
                "/// Hidden.\n//// Ordinary.\n/// Shown.\nfn five() {}\n",
                "fn five("
            ),
            Some(owned("Shown."))
        );
        let twice = "mod a {\n    fn same() {}\n}\nmod b {\n    fn same() {}\n}\n";
        assert!(std::panic::catch_unwind(|| doc_block(twice, "fn same(")).is_err());
    }

    /// The helper reads the real doc comments of this crate.
    #[test]
    fn the_helper_reads_the_real_files_of_this_crate() {
        let doc = doc_block(include_str!("check.rs"), "pub const FORBIDDEN_WORDS")
            .expect("FORBIDDEN_WORDS doc");
        assert!(doc.contains("never use"), "{doc}");
        let lib = module_doc(include_str!("lib.rs")).expect("crate doc");
        assert!(lib.contains("LINT_ATTRIBUTE") && lib.contains("ENCODING"));
    }
}
