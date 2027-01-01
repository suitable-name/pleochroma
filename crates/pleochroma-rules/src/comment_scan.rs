//! The rules for ids, history and retired names on a whole crate, with a list of today's
//! lines that only shrinks.

use std::{io, path::Path};

use crate::{
    Allow, Breach, FORBIDDEN_NAME, FORBIDDEN_NAMES, HISTORY, KnownBreaches, Scan, SourceFile,
    WORK_ITEM_ID, forbidden_names, history, uncovered, work_item_ids_but,
};

#[cfg(test)]
mod tests;

/// The extensions of the scripts, which a walk leaves out by itself.
const SCRIPTS: [&str; 3] = ["sh", "py", "ps1"];

/// The words of a file name that look like the number of a lane and are technical.
const TECHNICAL_WORDS: [&str; 11] = [
    "f16", "f32", "f64", "u8", "u16", "u32", "i32", "d50", "d65", "e2e", "win32",
];

/// Words below one path of a crate that look like an id and are none.
pub struct RealNames {
    /// The start of the paths the words hold for; empty for the whole crate.
    pub under: &'static str,
    /// The words, as they are written in a comment.
    pub words: &'static [&'static str],
    /// Why they are no ids. Must not be empty.
    pub reason: &'static str,
}

/// What a crate hands to [`assert_comment_rules`].
pub struct CommentRules {
    /// Folders beside the standard ones, for example `ui`.
    pub dirs: &'static [&'static str],
    /// Words of the crate that look like an id.
    pub names: &'static [RealNames],
    /// Breaches that are right and stay.
    pub stays: &'static [Allow],
    /// Rows and ceiling of the known breaches of `WORK_ITEM_ID` ([`KnownBreaches`]).
    pub ids: (&'static str, usize),
    /// Rows and ceiling of the known breaches of `HISTORY`.
    pub history: (&'static str, usize),
    /// Rows and ceiling of the known breaches of `FORBIDDEN_NAME`.
    pub forbidden: (&'static str, usize),
}

/// What one walk over a crate found.
struct CrateRead {
    breaches: Vec<Breach>,
    problems: Vec<String>,
    has_source: bool,
}

/// The breaches of the three rules below `base`, and the problems of the names of `rules`.
///
/// # Errors
///
/// Fails when a folder or a file cannot be read.
pub fn comment_breaches(
    base: &Path,
    rules: &CommentRules,
) -> io::Result<(Vec<Breach>, Vec<String>)> {
    let read = read_crate(base, rules)?;
    Ok((read.breaches, read.problems))
}

/// Fails when the crate at `base` has a breach that its lists do not hold, or holds less than
/// its lists say.
///
/// # Panics
///
/// With every problem at once; also when the crate cannot be read or has no `.rs` or `.slint`
/// file.
pub fn assert_comment_rules(base: &Path, rules: &CommentRules) {
    let read = read_crate(base, rules)
        .unwrap_or_else(|err| panic!("rules check cannot read {}: {err}", base.display()));
    assert!(read.has_source, "no source file found below {}", base.display());
    let (open, entries) = uncovered(&read.breaches, rules.stays, &[]);
    let mut problems = read.problems;
    problems.extend(entries);
    for (rule, (rows, ceiling)) in [
        (WORK_ITEM_ID, rules.ids),
        (HISTORY, rules.history),
        (FORBIDDEN_NAME, rules.forbidden),
    ] {
        match KnownBreaches::parse(rule, rows) {
            Ok(known) => problems.extend(known.problems(&open, ceiling)),
            Err(err) => problems.push(format!("the list of {rule}: {err}")),
        }
    }
    assert!(
        problems.is_empty(),
        "{}:\n{}",
        base.display(),
        problems.join("\n")
    );
}

/// The part of `path` that is named by a board, a lane or a finding, if there is one.
#[must_use]
pub fn named_by_a_board(path: &str) -> Option<&str> {
    let (folders, file) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    folders
        .split('/')
        .chain([stem])
        .find(|part| is_board_name(part))
}

fn is_board_name(part: &str) -> bool {
    let lane = concat!("se", "en");
    part.strip_prefix(lane)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
        || part.split('_').any(is_lane_word)
}

/// One to three small letters, one to three digits and at most one letter.
fn is_lane_word(word: &str) -> bool {
    if TECHNICAL_WORDS.contains(&word) {
        return false;
    }
    let letters = word.bytes().take_while(u8::is_ascii_lowercase).count();
    let rest = &word[letters..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let tail = &rest.as_bytes()[digits..];
    (1..=3).contains(&letters)
        && (1..=3).contains(&digits)
        && (tail.is_empty() || matches!(tail, [last] if last.is_ascii_lowercase()))
}

fn read_crate(base: &Path, rules: &CommentRules) -> io::Result<CrateRead> {
    let mut scan = Scan::standard(base).with_extensions(&SCRIPTS);
    for dir in rules.dirs {
        scan = scan.dir(dir);
    }
    let files = scan.walk()?;
    let mut breaches = Vec::new();
    let mut has_source = false;
    for file in &files {
        let path = file.path.as_str();
        has_source |= Path::new(path)
            .extension()
            .is_some_and(|ext| ext == "rs" || ext == "slint");
        if let Some(part) = named_by_a_board(path) {
            breaches.push(Breach {
                path: path.to_owned(),
                line: 1,
                rule: WORK_ITEM_ID,
                text: format!("the name of the file: {part}"),
                words: Vec::new(),
            });
        }
        // A file that is no UTF-8 is the breach of the encoding rule.
        let Some(text) = file.text() else {
            continue;
        };
        breaches.extend(work_item_ids_but(path, text, &names_for(path, rules)));
        breaches.extend(history(path, text));
        breaches.extend(forbidden_names(path, text, FORBIDDEN_NAMES));
    }
    breaches.sort();
    Ok(CrateRead {
        breaches,
        problems: name_problems(&files, rules),
        has_source,
    })
}

/// The words of `rules` that hold for `path`.
fn names_for(path: &str, rules: &CommentRules) -> Vec<&'static str> {
    rules
        .names
        .iter()
        .filter(|names| path.starts_with(names.under))
        .flat_map(|names| names.words.iter().copied())
        .collect()
}

fn normalized(text: &str) -> String {
    text.to_ascii_lowercase().replace(['-', '.'], "_")
}

/// The entries without a reason, and the words that let no breach pass.
fn name_problems(files: &[SourceFile], rules: &CommentRules) -> Vec<String> {
    let mut problems = Vec::new();
    for names in rules.names {
        if names.reason.trim().is_empty() {
            problems.push(format!(
                "no reason for the names below {}: {}",
                names.under,
                names.words.join(", ")
            ));
        }
        for word in names.words {
            if !is_used(word, names.under, files, rules) {
                problems.push(format!("no use for the name {word} below {}", names.under));
            }
        }
    }
    problems
}

/// Whether a file below `under` has more breaches without `word` than with it.
fn is_used(word: &str, under: &str, files: &[SourceFile], rules: &CommentRules) -> bool {
    let small = normalized(word);
    files
        .iter()
        .filter(|file| file.path.starts_with(under))
        .any(|file| {
            let Some(text) = file.text() else {
                return false;
            };
            if !normalized(text).contains(&small) {
                return false;
            }
            let all = names_for(&file.path, rules);
            let without: Vec<&str> = all.iter().copied().filter(|&name| name != word).collect();
            work_item_ids_but(&file.path, text, &without).len()
                > work_item_ids_but(&file.path, text, &all).len()
        })
}
