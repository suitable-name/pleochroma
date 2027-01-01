//! A finished export that no text calls unfinished: the Gem Cut Studio (`.gcs`) export.
//!
//! One comment, one string or one Markdown paragraph is read at a time, and it is a breach only
//! when it names the export and doubts it.

use std::path::Path;

use crate::{Breach, FINISHED_EXPORT, Scan, SourceText, flat};

/// The words that call an export unfinished, in lower case.
const DOUBTS: &[&str] = &[
    concat!("experi", "mental"),
    concat!("un", "tested"),
    concat!("un", "verified"),
    concat!("not been ", "checked"),
    concat!("not yet been ", "checked"),
    concat!("not been ", "opened"),
    concat!("not yet ", "opened"),
    concat!("check it in gem ", "cut studio"),
    concat!("check the file in gem ", "cut studio"),
    concat!("before cutting ", "from it"),
];

/// The word of doubt in a text that names the Gem Cut Studio export.
///
/// The export is named by `gcs` or "Gem Cut Studio", in any case. `None` for a text that does
/// not name it, or names it without doubting it.
#[must_use]
pub fn gcs_doubt(text: &str) -> Option<&'static str> {
    let lower = flat(text).to_lowercase();
    if !(lower.contains("gcs") || lower.contains("gem cut studio")) {
        return None;
    }
    DOUBTS.iter().copied().find(|doubt| lower.contains(doubt))
}

/// Every comment, string and Markdown paragraph of one file that doubts the export.
///
/// A Markdown paragraph also ends in front of a table row, a heading and a list item. A file
/// that is neither Markdown, Rust nor Slint has no breach.
#[must_use]
pub fn unfinished_gcs_export(path: &str, text: &str) -> Vec<Breach> {
    pieces(path, text)
        .into_iter()
        .filter_map(|(line, piece)| {
            let doubt = gcs_doubt(&piece)?;
            Some(Breach {
                path: path.to_owned(),
                line,
                rule: FINISHED_EXPORT,
                text: flat(&piece),
                words: vec![doubt.to_owned()],
            })
        })
        .collect()
}

/// Fails with every breach of the files of `scan`, and when the scan finds no file.
///
/// # Panics
///
/// On a breach, when the scan finds no file, and when a root cannot be read.
pub fn assert_gcs_export_is_finished(scan: &Scan) {
    let base = scan.base().display();
    let files = scan
        .walk()
        .unwrap_or_else(|error| panic!("rules check cannot read {base}: {error}"));
    assert!(!files.is_empty(), "no file found below {base}");
    let breaches: Vec<String> = files
        .iter()
        .flat_map(|file| {
            file.text()
                .map_or_default(|text| unfinished_gcs_export(&file.path, text))
        })
        .map(|breach| breach.to_string())
        .collect();
    assert_eq!(
        breaches,
        [] as [String; 0],
        "the Gem Cut Studio export is finished"
    );
}

/// The texts of a file that are read on their own, each with its first line.
fn pieces(path: &str, text: &str) -> Vec<(usize, String)> {
    match Path::new(path).extension().and_then(|ext| ext.to_str()) {
        Some("md") => markdown_pieces(text),
        Some("rs" | "slint") => {
            SourceText::new(path, text).map_or_default(|source| source_pieces(&source))
        }
        _ => Vec::new(),
    }
}

/// Every string, and every run of comment lines that stands as one paragraph.
fn source_pieces(source: &SourceText) -> Vec<(usize, String)> {
    let mut found: Vec<(usize, String)> = source
        .literals()
        .into_iter()
        .map(|literal| (literal.line, literal.text))
        .collect();
    let mut comments: Vec<(usize, String)> = Vec::new();
    let mut last_line = None;
    for comment in source.comments() {
        let goes_on = !comment.starts_paragraph && last_line == comment.line.checked_sub(1);
        last_line = Some(comment.line);
        match comments.last_mut() {
            Some((_, piece)) if goes_on => {
                piece.push(' ');
                piece.push_str(&comment.text);
            }
            _ => comments.push((comment.line, comment.text)),
        }
    }
    found.append(&mut comments);
    found
}

/// The paragraphs, table rows, headings and list items of a Markdown page.
fn markdown_pieces(text: &str) -> Vec<(usize, String)> {
    let mut found: Vec<(usize, String)> = Vec::new();
    let mut open = false;
    for (at, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            open = false;
            continue;
        }
        let starts = ["|", "#", "- ", "* "]
            .iter()
            .any(|mark| trimmed.starts_with(mark));
        match found.last_mut() {
            Some((_, piece)) if open && !starts => {
                piece.push(' ');
                piece.push_str(trimmed);
            }
            _ => found.push((at + 1, trimmed.to_owned())),
        }
        open = true;
    }
    found
}

#[cfg(test)]
mod tests {
    use std::{fs, panic, path::PathBuf};

    use super::{DOUBTS, assert_gcs_export_is_finished, gcs_doubt, unfinished_gcs_export};
    use crate::{FINISHED_EXPORT, Scan};

    const WORD: &str = concat!("experi", "mental");

    /// Both halves are needed: the export and the doubt.
    #[test]
    fn a_text_doubts_the_export_only_when_it_names_it() {
        let marked = concat!("Export .gcs (Experi", "mental)");
        assert_eq!(gcs_doubt(marked), Some(WORD));
        let folded = concat!("GEM CUT\n  STUDIO files are UN", "TESTED");
        assert_eq!(gcs_doubt(folded), Some(concat!("un", "tested")));
        for &doubt in DOUBTS {
            let said = format!("the .gcs file: {doubt}");
            assert_eq!(gcs_doubt(&said), Some(doubt), "{said}");
        }
        for clean in [
            "Export as Gem Cut Studio (.gcs)...",
            concat!("# Experi", "mental features bundle: physical color"),
            "A concave tier is written to a .gcs file as footnotes only.",
            "",
        ] {
            assert_eq!(gcs_doubt(clean), None, "{clean}");
        }
    }

    /// The text is read in pieces, and every kind of place is read.
    #[test]
    fn a_doubt_is_found_in_a_comment_a_string_and_a_paragraph() {
        let cases: [(&str, String, Option<usize>); 9] = [
            (
                "a.rs",
                format!("/// Writes a .gcs file.\n/// It is {WORD}.\nfn f() {{}}"),
                Some(1),
            ),
            (
                "a.rs",
                format!("/// Writes a .gcs file.\n\n/// This feature is {WORD}.\nfn f() {{}}"),
                None,
            ),
            (
                "a.slint",
                format!("\nText {{ text: \"Export .gcs ({WORD})\"; }}"),
                Some(2),
            ),
            (
                "a.rs",
                format!("let a = \".gcs\"; let b = \"{WORD}\";"),
                None,
            ),
            (
                "a.md",
                format!("## `.gcs` export ({WORD})\n\nIt is ready."),
                Some(1),
            ),
            (
                "a.md",
                format!("| `.gcs` | footnotes |\n| other | {WORD} |"),
                None,
            ),
            ("a.md", format!("The .gcs export\nis {WORD}."), Some(1)),
            ("a.toml", format!("# the .gcs export is {WORD}"), None),
            ("a.md", String::new(), None),
        ];
        for (path, text, line) in cases {
            let found = unfinished_gcs_export(path, &text);
            let lines: Vec<usize> = found.iter().map(|breach| breach.line).collect();
            assert_eq!(lines, Vec::from_iter(line), "{path}: {text}");
            for breach in found {
                assert_eq!(breach.rule, FINISHED_EXPORT);
                assert_eq!(breach.words, [WORD]);
            }
        }
    }

    /// The assertion fails on an empty scan and on a breach, and passes a clean folder.
    #[test]
    fn the_assertion_needs_a_file_and_no_doubt() {
        let root: PathBuf = std::env::temp_dir().join(format!(
            "pleochroma-rules-finished-{}",
            std::process::id()
        ));
        let run = |name: &str, text: Option<String>| {
            let folder = root.join(name);
            fs::create_dir_all(&folder).expect("a folder of the test");
            if let Some(text) = text {
                fs::write(folder.join("a.md"), text).expect("a file of the test");
            }
            panic::catch_unwind(|| {
                assert_gcs_export_is_finished(&Scan::new(&folder).dir("."));
            })
            .map_err(|cause| cause.downcast_ref::<String>().cloned().unwrap_or_default())
        };
        let empty = run("empty", None);
        let doubted = run(
            "doubted",
            Some(format!("## `.gcs` export ({WORD})\n\nIt is ready.")),
        );
        let clean = run(
            "clean",
            Some("A .gcs file.\n\nThis feature is ready.".to_owned()),
        );
        fs::remove_dir_all(&root).expect("the folder of the test is removed");
        assert!(
            empty.as_ref().is_err_and(|said| said.contains("no file")),
            "{empty:?}"
        );
        assert!(
            doubted.as_ref().is_err_and(|said| said.contains("a.md:1")),
            "{doubted:?}"
        );
        assert_eq!(clean, Ok(()));
    }
}
