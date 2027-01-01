//! The inputs before the modules moved, reconciled with the inputs of today.
//!
//! `old_inputs.tsv` beside this file is the frozen record: one line per earlier input with its
//! path, the rule that found it, the sha256 of its bytes with LF line ends and the number of
//! places that named it. `input_changes.tsv` says where every earlier input that is no input
//! any more went: `moved` or `merged` with the old and the new path, or `removed` with a path or
//! folder, how many inputs it covers and why.
//!
//! Both tables are read when the test runs. A literal include would make them hash inputs.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::Path,
};

use sha2::{Digest, Sha256};

use super::{Fixture, hash_inputs, pleochroma_dir};
use crate::source_hash::normalize_crlf;

/// The sha256 of the frozen record, with LF line ends.
const RECORD_SHA256: &str = "166593e6e86032e05f42b4ed7785d74fc64d383d496cf75344fe07d362935838";

/// One earlier input: its path and the digest of its bytes then.
struct OldInput<'a> {
    path: &'a str,
    digest: &'a str,
}

/// Where an earlier input that is no input any more went.
struct Moved<'a> {
    new: &'a str,
    merged: bool,
}

/// A reviewed removal of an earlier input, or of every earlier input of a folder.
struct Removed<'a> {
    prefix: &'a str,
    count: usize,
}

/// The rows of a tab-separated table, without comments and empty lines.
fn rows(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split('\t').collect())
}

/// The record's inputs; a line of another shape is a problem.
fn old_inputs<'a>(record: &'a str, problems: &mut Vec<String>) -> Vec<OldInput<'a>> {
    let mut old = Vec::new();
    let mut seen = BTreeSet::new();
    for fields in rows(record) {
        match fields.as_slice() {
            &[path, _rule, digest, _count] => {
                if !seen.insert(path) {
                    problems.push(format!("listed twice: {path}"));
                }
                old.push(OldInput { path, digest });
            }
            _ => problems.push(format!("not a record row: {fields:?}")),
        }
    }
    old
}

/// The moves and the removals of the table of changes.
fn changes<'a>(
    text: &'a str,
    problems: &mut Vec<String>,
) -> (BTreeMap<&'a str, Moved<'a>>, Vec<Removed<'a>>) {
    let mut moved = BTreeMap::new();
    let mut removed = Vec::new();
    for fields in rows(text) {
        match *fields.as_slice() {
            [kind @ ("moved" | "merged"), old, new] => {
                let merged = kind == "merged";
                if moved.insert(old, Moved { new, merged }).is_some() {
                    problems.push(format!("two rows for {old}"));
                }
            }
            ["removed", prefix, count, why] if !why.is_empty() => match count.parse() {
                Ok(count) => removed.push(Removed { prefix, count }),
                Err(_) => problems.push(format!("not a number of inputs: {count} ({prefix})")),
            },
            _ => problems.push(format!("not a change row: {fields:?}")),
        }
    }
    (moved, removed)
}

/// Whether the row for `prefix` (a path, or a folder that ends in `/`) covers `path`.
fn covers(prefix: &str, path: &str) -> bool {
    path == prefix || (prefix.ends_with('/') && path.starts_with(prefix))
}

/// The moves that name no earlier input, keep an input or lose their target.
fn check_moves(
    old: &[OldInput],
    moved: &BTreeMap<&str, Moved>,
    inputs: &BTreeSet<String>,
    problems: &mut Vec<String>,
) {
    let earlier: BTreeSet<&str> = old.iter().map(|input| input.path).collect();
    let mut targets = BTreeSet::new();
    for (&from, to) in moved {
        if !earlier.contains(from) {
            problems.push(format!("row names no earlier input: {from}"));
        }
        if inputs.contains(from) {
            problems.push(format!("still an input: {from}"));
        }
        if !inputs.contains(to.new) {
            problems.push(format!("missing: {} (was {from})", to.new));
        }
        let shared = !targets.insert(to.new) || earlier.contains(to.new);
        if shared && !to.merged {
            problems.push(format!("duplicate: {from} moved onto {}", to.new));
        }
    }
}

/// Every earlier input that is gone without a row, and every row that does not hold.
///
/// An input of `record` is kept when its path is still in `inputs`. New inputs need no row:
/// the reviewed include list of the parent module decides about those.
fn reconcile_history(record: &str, table: &str, inputs: &BTreeSet<String>) -> Vec<String> {
    let mut problems = Vec::new();
    let old = old_inputs(record, &mut problems);
    if old.is_empty() {
        problems.push("the record of earlier inputs is empty".to_owned());
        return problems;
    }
    let (moved, removed) = changes(table, &mut problems);
    check_moves(&old, &moved, inputs, &mut problems);
    let mut counted = vec![0_usize; removed.len()];
    for input in &old {
        if inputs.contains(input.path) || moved.contains_key(input.path) {
            continue;
        }
        let row = removed
            .iter()
            .enumerate()
            .filter(|(_, row)| covers(row.prefix, input.path))
            .max_by_key(|(_, row)| row.prefix.len());
        match row {
            Some((index, _)) => counted[index] += 1,
            None => problems.push(format!("lost: {}", input.path)),
        }
    }
    for (row, found) in removed.iter().zip(counted) {
        if row.count != found {
            problems.push(format!(
                "removed {}: the row says {}, the tree lacks {found}",
                row.prefix, row.count
            ));
        }
    }
    problems
}

/// The lowercase hex sha256 of `bytes`.
fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// The earlier inputs whose bytes differ today, at the path they have today.
fn changed_contents(record: &str, table: &str, root: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    let old = old_inputs(record, &mut problems);
    let (moved, _) = changes(table, &mut problems);
    for input in &old {
        let now = moved.get(input.path).map_or(input.path, |to| to.new);
        let Ok(bytes) = fs::read(root.join(now)) else {
            continue;
        };
        if hex_sha256(&normalize_crlf(&bytes)) != input.digest {
            problems.push(format!("changed: {now}"));
        }
    }
    problems
}

/// A table of this module's folder, with LF line ends.
fn table(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("source_files/inventory_tests")
        .join(name);
    let bytes = fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    String::from_utf8(normalize_crlf(&bytes)).expect("a UTF-8 table")
}

/// Every input of the record is still an input or has a row, and every row holds. Fails when an
/// earlier input disappears, a row's target is lost or the record is changed or missing.
#[test]
fn every_earlier_input_is_kept_or_has_a_row() {
    let record = table("old_inputs.tsv");
    assert_eq!(
        hex_sha256(record.as_bytes()),
        RECORD_SHA256,
        "the frozen record changed"
    );
    let differences = reconcile_history(
        &record,
        &table("input_changes.tsv"),
        &hash_inputs(pleochroma_dir()),
    );
    assert_eq!(differences, [] as [String; 0]);
}

/// The files of the earlier fixture tree at their places today: `before.rs` is `moved.rs`, two
/// data files hold the same bytes and `src/note.txt` is an include no list names.
const NOW: &[(&str, &str)] = &[
    (
        "src/lib.rs",
        "mod moved;\nconst A: &str = include_str!(\"../data/a.txt\");\n\
         const B: &str = include_str!(\"../data/b.txt\");\nconst N: &str = include_str!(\"note.txt\");\n",
    ),
    ("src/moved.rs", "// moved\n"),
    ("src/note.txt", "note\n"),
    ("data/a.txt", "1 2 3\n"),
    ("data/b.txt", "1 2 3\n"),
];

const MOVE_ROW: &str = "moved\tsrc/before.rs\tsrc/moved.rs\n";

/// The frozen record of the fixture, made from [`NOW`] with the earlier path of the moved file.
fn fixture_record() -> String {
    NOW.iter().fold(String::new(), |mut record, &(path, contents)| {
        let path = if path == "src/moved.rs" {
            "src/before.rs"
        } else {
            path
        };
        let digest = hex_sha256(contents.as_bytes());
        let _ = writeln!(record, "{path}\tmod\t{digest}\t1");
        record
    })
}

/// The problems and the changed files of the fixture tree with `edits` written over it.
fn outcome(case: &str, table: &str, edits: &[(&str, &str)]) -> (Vec<String>, Vec<String>) {
    let mut files = NOW.to_vec();
    files.extend_from_slice(edits);
    let tree = Fixture::new(case, &files);
    let inputs = super::crate_files(&tree.0, "src/lib.rs");
    let record = fixture_record();
    (
        reconcile_history(&record, table, &inputs),
        changed_contents(&record, table, &tree.0),
    )
}

/// An approved move passes; a changed byte in a file no list names, a lost one of two equal
/// files, a move without its row, stale rows and an empty record are each named. Fails when only
/// listed canaries or only contents are compared.
#[test]
fn the_history_comparison_names_each_deviation() {
    let none = [] as [String; 0];
    assert_eq!(
        outcome("history-same", MOVE_ROW, &[]),
        (none.to_vec(), none.to_vec())
    );
    assert_eq!(
        outcome("history-byte", MOVE_ROW, &[("src/note.txt", "nope\n")]).1,
        ["changed: src/note.txt"]
    );
    let without_b = "mod moved;\nconst A: &str = include_str!(\"../data/a.txt\");\n\
                     const N: &str = include_str!(\"note.txt\");\n";
    assert_eq!(
        outcome("history-lost", MOVE_ROW, &[("src/lib.rs", without_b)]).0,
        ["lost: data/b.txt"]
    );
    assert_eq!(
        outcome("history-unrowed", "", &[]).0,
        ["lost: src/before.rs"]
    );
    let stale = format!("{MOVE_ROW}removed\tdata/\t2\tdropped\n");
    assert_eq!(
        outcome("history-stale", &stale, &[]).0,
        ["removed data/: the row says 2, the tree lacks 0"]
    );
    assert_eq!(
        reconcile_history("", MOVE_ROW, &BTreeSet::new()),
        ["the record of earlier inputs is empty"]
    );
}
