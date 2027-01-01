//! The thread-local rule: every `thread_local!` static of a crate is a row of the caller's
//! allow list with its reason.
//!
//! A thread-local that memoizes a per-call value is a defect (a caller on another thread sees
//! another value), so the only thread-locals allowed are counters and switches that no result
//! reads, plus a few resource tables. The source is plain text, so no feature is needed. A crate
//! reads only its own files: the caller passes its crate directory and its roots below it, and
//! every path is relative to that directory.

use std::{
    collections::BTreeSet,
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
};

use crate::lexer::{Kind, Syntax, classify, is_word_byte, masked};

/// Placeholder name of a `thread_local!` block, or a part of one, that holds no readable
/// `static`.
pub const UNPARSED: &str = "<no static found>";

/// One allowed static: (path from the crate directory, static name, reason).
pub type ThreadLocalRow = (&'static str, &'static str, &'static str);

const fn opens(byte: u8) -> bool {
    matches!(byte, b'(' | b'[' | b'{')
}

const fn closes(byte: u8) -> bool {
    matches!(byte, b')' | b']' | b'}')
}

pub fn skip_white(code: &[u8], mut at: usize) -> usize {
    while code.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

/// The end of the word that starts at `at` (`at` itself when no word starts there).
pub fn word_end(code: &[u8], mut at: usize) -> usize {
    while code.get(at).copied().is_some_and(is_word_byte) {
        at += 1;
    }
    at
}

/// The position of the delimiter that closes the one at `open`.
fn closing(code: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, &byte) in code.iter().enumerate().skip(open) {
        if opens(byte) {
            depth += 1;
        } else if closes(byte) {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

/// Finds the opening delimiters of calls to `name` in masked Rust code.
fn invocation_openings<'a>(code: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    let bytes = code.as_bytes();
    code.match_indices(name).filter_map(move |(at, _)| {
        let starts = at == 0 || !is_word_byte(bytes[at - 1]);
        let bang = skip_white(bytes, at + name.len());
        if !starts || bytes.get(bang) != Some(&b'!') {
            return None;
        }
        let open = skip_white(bytes, bang + 1);
        bytes.get(open).copied().is_some_and(opens).then_some(open)
    })
}

/// The body of every invocation of `name`, or `None` if its delimiter is never closed.
pub fn invocation_ranges(code: &str, name: &str) -> Vec<Option<Range<usize>>> {
    invocation_openings(code, name)
        .map(|open| closing(code.as_bytes(), open).map(|end| open + 1..end))
        .collect()
}

/// Where the earliest unclosed body begins, through the end of the source.
pub fn unclosed_invocation_body(code: &str, name: &str) -> Option<Range<usize>> {
    invocation_openings(code, name)
        .find(|&open| closing(code.as_bytes(), open).is_none())
        .map(|open| open + 1..code.len())
}

/// Where the item that goes on at `at` ends (just after its `;`, or the end of the body), and
/// whether the word `static` stands outside every delimiter before that: a missing `;`.
fn item_end(body: &str, mut at: usize) -> (usize, bool) {
    let bytes = body.as_bytes();
    let mut depth = 0_usize;
    let mut runs_on = false;
    while at < bytes.len() {
        let byte = bytes[at];
        if is_word_byte(byte) {
            let end = word_end(bytes, at);
            let lifetime = at > 0 && bytes[at - 1] == b'\'';
            runs_on |= depth == 0 && !lifetime && &body[at..end] == "static";
            at = end;
            continue;
        }
        if opens(byte) {
            depth += 1;
        } else if closes(byte) {
            depth = depth.saturating_sub(1);
        } else if byte == b';' && depth == 0 {
            return (at + 1, runs_on);
        }
        at += 1;
    }
    (at, runs_on)
}

/// The start of the declaration at `at`, past its attributes and visibility.
fn declaration_start(bytes: &[u8], mut at: usize) -> usize {
    loop {
        at = skip_white(bytes, at);
        if bytes.get(at) != Some(&b'#') {
            break;
        }
        let open = skip_white(bytes, at + 1);
        if bytes.get(open) != Some(&b'[') {
            return at;
        }
        match closing(bytes, open) {
            Some(end) => at = end + 1,
            None => return at,
        }
    }
    let end = word_end(bytes, at);
    if &bytes[at..end] == b"pub" {
        at = skip_white(bytes, end);
        if bytes.get(at) == Some(&b'(') {
            at = closing(bytes, at).map_or(at, |end| skip_white(bytes, end + 1));
        }
    }
    at
}

/// The name of the `static NAME:` that starts at `at`, and the position after the colon.
pub fn static_head(body: &str, at: usize) -> Option<(&str, usize)> {
    let bytes = body.as_bytes();
    let keyword = word_end(bytes, at);
    if &body[at..keyword] != "static" {
        return None;
    }
    let start = skip_white(bytes, keyword);
    let end = word_end(bytes, start);
    let colon = skip_white(bytes, end);
    (end > start && bytes.get(colon) == Some(&b':')).then(|| (&body[start..end], colon + 1))
}

/// The statics of the body of one `thread_local!`; [`UNPARSED`] for each part that is no
/// `static` declaration, and for a body that holds none.
fn statics_of(body: &str) -> Vec<String> {
    let bytes = body.as_bytes();
    let mut names = Vec::new();
    let mut at = 0;
    while skip_white(bytes, at) < bytes.len() {
        let start = declaration_start(bytes, at);
        let head = static_head(body, start);
        let (end, runs_on) = item_end(body, head.map_or(start, |(_, after)| after));
        if let Some((name, _)) = head {
            names.push(name.to_owned());
        }
        if head.is_none() || runs_on {
            names.push(UNPARSED.to_owned());
        }
        at = end;
    }
    if names.is_empty() {
        names.push(UNPARSED.to_owned());
    }
    names
}

/// Every `(path, static name)` of the `thread_local!` blocks of one file's text.
#[must_use]
pub fn scan_text(rel: &str, text: &str) -> Vec<(String, String)> {
    let kinds = classify(text, Syntax::Rust);
    let code = masked(text, &kinds, |kind| kind == Kind::Code);
    invocation_ranges(&code, "thread_local")
        .into_iter()
        .flat_map(|body| {
            body.map_or_else(|| vec![UNPARSED.to_owned()], |range| statics_of(&code[range]))
        })
        .map(|name| (rel.to_owned(), name))
        .collect()
}

/// Appends every `.rs` file below `dir` to `files`.
pub fn walk(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(&path, files)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// Reads every `.rs` file below the `roots` of `crate_dir`: the number of files read and the
/// `(path relative to crate_dir, static name)` sites found.
///
/// # Errors
///
/// Fails when a root or a file cannot be read, or a file is not UTF-8.
pub fn scan_thread_locals(
    crate_dir: &Path,
    roots: &[&str],
) -> io::Result<(usize, BTreeSet<(String, String)>)> {
    let mut files = Vec::new();
    for root in roots {
        walk(&crate_dir.join(root), &mut files)?;
    }
    let mut sites = BTreeSet::new();
    for path in &files {
        let text = fs::read_to_string(path)?;
        let rel = path.strip_prefix(crate_dir).unwrap_or(path);
        sites.extend(scan_text(&rel.to_string_lossy().replace('\\', "/"), &text));
    }
    Ok((files.len(), sites))
}

/// The `path: NAME` lines of a list of keys.
fn listing<'a>(keys: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    keys.map(|(path, name)| format!("{path}: {name}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Checks the thread-locals below the `roots` of `crate_dir` against `allowed`.
///
/// The scan reads at least `min_files` files and finds at least `min_sites` sites (so a walker
/// that reads nothing fails), no row is listed twice or lacks a reason, every site is a row, and
/// every row is a site.
///
/// # Panics
///
/// On any of those failures, and when a root cannot be read.
pub fn assert_thread_locals_listed(
    crate_dir: &Path,
    roots: &[&str],
    allowed: &[ThreadLocalRow],
    min_files: usize,
    min_sites: usize,
) {
    let (file_count, sites) = match scan_thread_locals(crate_dir, roots) {
        Ok(scan) => scan,
        Err(err) => panic!(
            "thread-local scan cannot read {}: {err}",
            crate_dir.display()
        ),
    };
    let unlisted = "thread-locals without a row (a memo of a per-call value is a defect; a counter needs its reason):";
    if let Some(problem) = list_problems(unlisted, file_count, &sites, allowed, min_files, min_sites)
    {
        panic!("{problem}");
    }
}

/// The first difference between a scan and its inventory, with the path and name of each site.
pub fn list_problems(
    unlisted: &str,
    files: usize,
    sites: &BTreeSet<(String, String)>,
    allowed: &[ThreadLocalRow],
    min_files: usize,
    min_sites: usize,
) -> Option<String> {
    if files < min_files {
        return Some(format!("the scan read only {files} files (floor {min_files})"));
    }
    if sites.len() < min_sites {
        return Some(format!(
            "the scan found only {} sites (floor {min_sites})",
            sites.len()
        ));
    }
    let rows: BTreeSet<(&str, &str)> = allowed
        .iter()
        .map(|&(path, name, _)| (path, name))
        .collect();
    if rows.len() != allowed.len() {
        return Some("the allow list holds two rows for one static".to_owned());
    }
    let empty = listing(
        allowed
            .iter()
            .filter(|(_, _, reason)| reason.trim().is_empty())
            .map(|&(path, name, _)| (path, name)),
    );
    if !empty.is_empty() {
        return Some(format!("rows without a reason:\n{empty}"));
    }

    let found: BTreeSet<(&str, &str)> = sites
        .iter()
        .map(|(path, name)| (path.as_str(), name.as_str()))
        .collect();
    let missing = listing(found.difference(&rows).copied());
    if !missing.is_empty() {
        return Some(format!("{unlisted}\n{missing}"));
    }
    let stale = listing(rows.difference(&found).copied());
    if !stale.is_empty() {
        return Some(format!("rows whose static no longer exists:\n{stale}"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{ThreadLocalRow, UNPARSED, invocation_ranges, list_problems, scan_text};
    use std::collections::BTreeSet;

    #[test]
    fn a_listed_scan_names_every_kind_of_mistake() {
        let sites = BTreeSet::from([("a.rs".to_owned(), "A".to_owned())]);
        let row: ThreadLocalRow = ("a.rs", "A", "A reason.");
        let stale: ThreadLocalRow = ("a.rs", "B", "A reason.");
        let empty: ThreadLocalRow = ("a.rs", "A", " ");
        let check = |rows: &[ThreadLocalRow], min_files, min_sites| {
            list_problems("no row:", 1, &sites, rows, min_files, min_sites)
        };

        assert_eq!(check(&[row], 1, 1), None);
        let unlisted = check(&[], 1, 1).expect("a missing row");
        assert!(unlisted.starts_with("no row:") && unlisted.contains("a.rs: A"));
        let stale = check(&[row, stale], 1, 1).expect("a stale row");
        assert!(stale.contains("rows whose static no longer exists") && stale.contains("a.rs: B"));
        assert!(
            check(&[row, row], 1, 1)
                .is_some_and(|text| text.contains("two rows for one static"))
        );
        assert!(
            check(&[empty], 1, 1)
                .is_some_and(|text| text.contains("without a reason") && text.contains("a.rs: A"))
        );
        assert!(
            check(&[row], 2, 1)
                .is_some_and(|text| text.contains("read only 1 files") && text.contains("floor 2"))
        );
        assert!(
            check(&[row], 1, 2)
                .is_some_and(|text| text.contains("found only 1 sites") && text.contains("floor 2"))
        );
    }

    #[test]
    fn invocation_ranges_find_only_the_named_macro_bodies() {
        let code = "window_local! { A } ::std::thread_local ! [ B ] thread_local! { C";
        let thread_bodies: Vec<_> = invocation_ranges(code, "thread_local")
            .into_iter()
            .map(|body| body.map(|range| &code[range]))
            .collect();
        let window_bodies: Vec<_> = invocation_ranges(code, "window_local")
            .into_iter()
            .map(|body| body.map(|range| &code[range]))
            .collect();
        assert_eq!(thread_bodies, [Some(" B "), None]);
        assert_eq!(window_bodies, [Some(" A ")]);
    }

    fn names(text: &str) -> Vec<String> {
        scan_text("a.rs", text)
            .into_iter()
            .map(|(_, name)| name)
            .collect()
    }

    #[test]
    fn a_block_with_one_static_yields_its_name() {
        let text = "thread_local! {\n    static COUNT: Cell<u32> = Cell::new(0);\n}\n";
        assert_eq!(names(text), ["COUNT"]);
    }

    #[test]
    fn a_block_with_two_statics_yields_both_in_order() {
        let text = "std::thread_local! {\n    pub(crate) static A: Cell<u8> = Cell::new(0);\n    // static B: ignored\n    static C: Cell<u8> = Cell::new(1); // static D: ignored\n}\n";
        assert_eq!(names(text), ["A", "C"]);
    }

    #[test]
    fn a_const_initialised_static_yields_its_name() {
        let text = "thread_local! {\n    static FLAG: Cell<bool> = const { Cell::new(false) };\n}\nfn after() {}\n";
        assert_eq!(names(text), ["FLAG"]);
    }

    #[test]
    fn a_block_without_a_readable_static_is_unparsed_and_carries_the_path() {
        let found = scan_text("dir/b.rs", "thread_local! {\n    let x = 1;\n}\n");
        assert_eq!(found, [("dir/b.rs".to_owned(), UNPARSED.to_owned())]);
    }

    /// Every static of a block is read, on the opening line, after another on
    /// one line, and behind a path or blank before the `!`. Fails when one static per line is
    /// read or the opening line is skipped.
    #[test]
    fn a_listed_static_cannot_hide_a_second_one() {
        let same_line = "thread_local! { static A: Cell<u8> = Cell::new(0); static B: Cell<u8> = Cell::new(0); }\n";
        assert_eq!(names(same_line), ["A", "B"]);
        let opening = "std::thread_local! { static B: Cell<u8> = const { Cell::new(0) };\n    #[cfg(test)]\n    /* static C: u8; */\n    pub(super) static A: [u8; 2] = const {\n        let text = \"}; static D: u8 = 0;\";\n        [0; 2]\n    };\n}\n";
        assert_eq!(names(opening), ["B", "A"]);
        let spaced = "#[cfg(test)] ::std::thread_local ! (static B: &'static str = \"x\");\n";
        assert_eq!(names(spaced), ["B"]);
        assert_eq!(
            names("const S: &str = \"thread_local! { static E: u8 = 0; }\";\n"),
            [] as [&str; 0]
        );
    }

    /// A part that is no static declaration is reported beside the statics
    /// that are read. Fails when the block counts as read once one name was found.
    #[test]
    fn an_unreadable_part_is_reported_beside_the_readable_ones() {
        let extra = "thread_local! {\n    static A: u8 = 0;\n    other!(B);\n}\n";
        assert_eq!(names(extra), ["A", UNPARSED]);
        let no_semicolon = "thread_local! {\n    static A: u8 = 0\n    static B: u8 = 1;\n}\n";
        assert_eq!(names(no_semicolon), ["A", UNPARSED]);
        assert_eq!(
            names("thread_local! {\n    static A: u8 = 0;\n"),
            [UNPARSED]
        );
        assert_eq!(names("thread_local! {}\n"), [UNPARSED]);
    }

    #[test]
    fn text_without_a_block_yields_nothing() {
        assert_eq!(
            names("// thread_local! in a comment is no block\nfn f() {}\n"),
            [] as [&str; 0]
        );
    }
}
