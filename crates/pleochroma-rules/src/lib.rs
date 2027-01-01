//! The source-tree rules of the Pleochroma workspace, as one checker that every crate's rules
//! test calls (the crates' `tests/rules.rs` files, and this crate's own).
//!
//! It is test support: a dev-dependency. The rules use the standard library only; the evidence
//! ledgers ([`evidence`]) and [`members_of`] also read cargo manifests with `toml`. A caller
//! names its roots with a [`Scan`] (directories and single files below a base directory;
//! [`Scan::standard`] is the usual crate layout), gets every breach back as a [`Breach`] (path, line, rule, text), and
//! fails with the full sorted list through [`assert_clean`]. A breach that must stay is listed
//! by the caller as an [`Allow`] entry (path, rule, exact text and a reason); one entry covers
//! exactly one breach, and an entry that matches no breach is itself a failure, so a stale
//! entry cannot linger. An [`AllowFile`] covers every breach of one rule and one term in one
//! file (a module that is about its term on every page); it too must cover at least one. A
//! wording entry covers its own term only: a line with a second forbidden word stays a breach.
//!
//! The rules:
//!
//! - [`LINT_ATTRIBUTE`]: `#[allow(..)]`, `#[expect(..)]`, the inner forms `#![allow(..)]` and
//!   `#![expect(..)]`, `allow` or `expect` inside `#[cfg_attr(..)]`, and `clippy` as a cfg
//!   predicate (`#[cfg(clippy)]`, `#[cfg(not(clippy))]`, `#[cfg_attr(clippy, ..)]`). Only code
//!   counts: an attribute named in a comment, a doc comment or a string literal (raw strings
//!   included) is not a breach.
//! - [`FUNCTION_LENGTH`]: a `fn` item of a `.wgsl` file whose body counts more than
//!   [`MAX_FUNCTION_LINES`] lines. The count is the one of clippy's `too_many_lines`: the lines
//!   from the one of the opening brace to the one of the closing brace, both included, without
//!   the blank lines and the lines that hold only a comment. Always on for `.wgsl` files; the
//!   breach text is `fn name: N code lines (limit 100)`.
//! - [`LINTS_TABLE`]: a `Cargo.toml` with a `package` table whose root does not set
//!   `lints.workspace = true` (as `[lints] workspace = true` or as a dotted key). The manifest
//!   is read as TOML, so comments, strings and other tables count for nothing, and a manifest
//!   that cannot be read is a breach. A virtual workspace manifest is exempt.
//! - [`FILE_LENGTH`]: a file over [`MAX_FILE_LINES`] lines. The extensions that count are set
//!   with [`Scan::length_extensions`] (default the source files, `rs` and `slint`).
//! - [`SPELLING`]: the British spelling of "color", in any case. In `.rs` and `.slint` files
//!   only comments and string literals are looked at (identifiers are code; a string that is a
//!   serde or file key goes into the caller's allow list); in every other checked file the
//!   whole text. In comments, inline code spans and intra-doc link targets name code and are
//!   not looked at.
//! - [`WORDING`]: words that the docs never use: in `.md` files (READMEs and the manual), in the
//!   string literals and doc comments (`///`, `//!`) of `.rs` and `.slint` files, and in the
//!   `description` of a `Cargo.toml`. In doc comments, inline code spans and intra-doc link
//!   targets name code and are not looked at; identifiers, code and plain comments are exempt.
//!   Every term is checked on every one of these surfaces, the physics terms included: a
//!   physics term that must stay is an allow-list entry with its reason (a string shown only
//!   with the physics-color feature, a doc comment of the physics field), or it is reworded. "ML" is not a term: it would also match the
//!   unit.
//!   The words of [`FORBIDDEN_WORDS`] match as whole words, the stems of [`FORBIDDEN_STEMS`]
//!   as word starts, in any case. White space and hyphens between the words of a phrase are
//!   the same, also across a line break. A term that must stay (a test's
//!   banned-word list, a text shown only behind `physical-color`) is an allow-list entry with
//!   a reason.
//! - [`DOC_WORDING`]: the wording rule applied to line doc comments alone.
//! - [`BRITISH_FORM`]: British forms in documents and user-facing strings.
//! - [`FORBIDDEN_NAME`]: a retired name in comments, strings or documents.
//! - [`WORK_ITEM_ID`]: a reference to a work item in prose or a Rust function name.
//! - [`HISTORY`]: references to past implementations or dated change notes in prose.
//! - [`ENCODING`]: valid UTF-8, no byte order mark, no carriage return without a line feed,
//!   one line-ending style per file.
//! - [`THREAD_START`]: a Rust thread start through a bare, builder, or scoped call, or an import
//!   of the bare call.
//! - [`COLOR_LITERAL`]: a color written directly in a Slint value.
//! - [`FINISHED_EXPORT`]: a comment, string or Markdown paragraph that names the Gem Cut Studio
//!   export and calls it unfinished ([`unfinished_gcs_export`]).
//! - [`THREAD_SPAWN`]: a bare `thread::spawn` (also `std::thread::spawn`) in code. Off unless
//!   the caller turns it on for a root with [`Scan::forbid_thread_spawn_in`].
//! - [`PATH_ATTRIBUTE`]: a `#[path = ".."]` attribute, or a `path = ".."` entry of a
//!   `cfg_attr(..)`, in code (the module tree matches the folder tree). Only code counts: the
//!   same text in a comment, a doc comment or a string literal (raw strings included) is not a
//!   breach. On in [`Scan::standard`] (so in [`assert_crate_clean`]); a [`Scan::new`] turns it
//!   on with [`Scan::forbid_path_attribute`]. The breach text is the attribute. The wiring
//!   rule below follows the folder tree only and does not read the attribute.
//! - [`UNWIRED_FILE`]: a `.rs` file found in a scanned directory that no `mod` declaration
//!   reaches from a crate root (`src/lib.rs`, `src/main.rs`, `src/bin`, `build.rs`, the
//!   `tests`, `benches` and `examples` files), so the compiler never sees it. Declarations
//!   count only as code (not in comments or strings) and whatever `cfg` they carry; single
//!   files added with [`Scan::file`] are never reported.
//!
//! Two readers serve rules that a text search cannot state: [`linked_system_blocks`] finds
//! `link` attributes on system-ABI foreign blocks whatever their layout, and
//! [`read_workflow`] reads the commands of a workflow's `run` steps and tells which of them
//! compile with a bare `rustc`.
//!
//! The walker is public ([`Scan::walk`], [`SourceFile`]) so that a crate-local rule can read
//! the same files with the same exclusions: directories named `target` and names that start
//! with a dot are never entered.
//!
//! # Helpers for text pins
//!
//! - [`assert_comment_rules`] holds a whole crate, its file names included, to
//!   [`WORK_ITEM_ID`], [`HISTORY`] and [`FORBIDDEN_NAME`] (with [`FORBIDDEN_NAMES`]), with a
//!   list of known breaches per rule that only shrinks ([`CommentRules`]).
//! - [`SourceText`] reads code, comments and string literals with aligned character positions;
//!   `block_after` gives the block behind a piece of Rust or Slint code.
//!   [`SlintTree`] reads its elements, bindings, handlers and conditions, and with `callbacks`,
//!   `renames` and `code` the declared callbacks, the renames of imports and exports and the code
//!   of a block.
//! - [`KnownBreaches`] records the counts of findings that have fixes planned.
//! - [`retired_in`] finds the old names of things ([`RETIRED`]) in a text that a user reads, for
//!   the rules tests of the programs.
//! - [`check_facts`] compares values read from documents with the values supplied by code.
//!
//! - [`doc_block`] returns the doc comment of a named item and [`module_doc`] the leading `//!`
//!   block of a file, each flattened to one line of text, so a pin asserts its sentence on the
//!   block of its item and fails when the item or its text moves.
//!
//! - [`cargo_test_filters`], [`cargo_test_steps`], [`test_paths`], [`filters_without_tests`]
//!   and [`dead_script_filters`] check that every `cargo test` filter of a run script that
//!   names a package is a substring of the full libtest path of a `#[test]` fn that the step's
//!   target compiles. The paths come from the module tree (`mod` declarations from the crate
//!   root), not from a directory listing. [`test_inventory`], [`unreached_pins`] and
//!   [`unwanted_ignored`] check that a pin script runs every test pinned to x86_64 Linux and
//!   never a test that writes files, nor an ignored test of another crate.
//!
//! - [`assert_thread_locals_listed`] checks that every `thread_local!` static below the roots of
//!   a crate is a row of the caller's allow list with a reason; a crate reads only its own files.
//! - [`assert_shared_statics_listed`] checks the same inventory for process-wide locks and atomics.
//!
//! - [`reconcile_tests`] compares two test inventories by package, target, features and test
//!   path, with the reviewed renames and retirements, so a test lost in a move is named even
//!   when the totals match.
//!
//! - [`production_part`] is a Rust file without the items that only a test build compiles
//!   ([`is_test_gate`]). [`production_files`] walks the shipped module tree, and
//!   [`workspace_members`] reads the workspace members from the root manifest.
//!
//! - [`assert_no_press_thief`] reads `.slint` trees for a `FocusScope` that takes the first
//!   click from a `TouchArea` under it ([`press_thieves`]).
//!
//! - [`mouse_only`] reads a `.slint` tree for a control that the mouse presses and the keys do
//!   not reach.
//!
//! The crate checks its own rules with in-memory samples (a breach and a clean text per rule),
//! so a rule that matches nothing cannot pass unnoticed.

use std::{fmt, path::Path};

mod check;
mod comment_rules;
mod comment_scan;
mod doc_block;
mod doc_fact;
pub mod evidence;
mod finished_export;
mod foreign_blocks;
mod function_length;
mod identity;
mod known;
mod lexer;
mod manifest;
mod members;
mod path_attribute;
mod production_files;
mod production_part;
mod prose_rules;
mod retired_names;
mod script_filters;
mod shell_commands;
mod shared_statics;
mod slint_colors;
mod slint_controls;
mod slint_press;
mod slint_tree;
mod source_text;
mod test_paths;
mod thread_locals;
mod thread_starts;
mod walk;
mod wiring;
mod workflow;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_exact;

pub use check::{
    FORBIDDEN_SPELLING, FORBIDDEN_STEMS, FORBIDDEN_WORDS, Rules, check_source, code_identifiers,
    code_view,
};
pub use comment_rules::{history, work_item_ids, work_item_ids_but};
pub use comment_scan::{
    CommentRules, RealNames, assert_comment_rules, comment_breaches, named_by_a_board,
};
pub use doc_block::{doc_block, module_doc};
pub use doc_fact::{
    Fact, Rel, check_facts, doc_before, protocol_numbers, try_check_facts, values_after,
    words_with_prefix,
};
pub use finished_export::{assert_gcs_export_is_finished, gcs_doubt, unfinished_gcs_export};
pub use foreign_blocks::{LinkedBlock, linked_system_blocks};
pub use identity::{
    ListedTest, TestChange, TestId, listed_from_libtest, parse_test_changes, parse_test_inventory,
    reconcile_tests,
};
pub use known::{KnownBreaches, assert_only_known};
pub use lexer::{Syntax, literal_spans};
pub use members::{members_of, workspace_members};
pub use production_files::production_files;
pub use production_part::{is_test_gate, production_part};
pub use prose_rules::{
    FORBIDDEN_NAMES, ForbiddenName, british_forms, doc_comment_wording, forbidden_names,
};
pub use retired_names::{
    RETIRED, Retired, TECHNICAL, Technical, is_technical, retired_among, retired_in,
};
pub use script_filters::{cargo_test_commands, cargo_test_filters, filters_of, package_of};
pub use shared_statics::{assert_shared_statics_listed, scan_shared_statics, scan_shared_statics_text};
pub use slint_colors::slint_color_literals;
pub use slint_controls::{MouseOnly, mouse_only};
pub use slint_press::{
    PressException, PressReport, PressThief, assert_no_press_thief, press_thieves,
};
pub use slint_tree::{SlintBinding, SlintBlock, SlintCallback, SlintTree, slint_heirs};
pub use source_text::{Comment, Literal, SourceText, flat, squeezed};
pub use test_paths::{
    TestInventory, TestTarget, cargo_test_steps, dead_script_filters, filters_without_tests,
    test_inventory, test_names, test_paths, unreached_pins, unwanted_ignored,
};
pub use thread_locals::{
    ThreadLocalRow, UNPARSED, assert_thread_locals_listed, scan_text, scan_thread_locals,
};
pub use thread_starts::{problems, thread_starts};
pub use walk::{DEFAULT_EXTENSIONS, STANDARD_DIRS, STANDARD_FILES, Scan, SourceFile, check_file};
pub use workflow::{Workflow, WorkflowCommand, read_workflow};

/// An `allow` or `expect` lint attribute in code.
pub const LINT_ATTRIBUTE: &str = "LINT_ATTRIBUTE";
/// A file over [`MAX_FILE_LINES`] lines.
pub const FILE_LENGTH: &str = "FILE_LENGTH";
/// The forbidden spelling of "color".
pub const SPELLING: &str = "SPELLING";
/// A forbidden word in a `.md` doc.
pub const WORDING: &str = "WORDING";
/// A forbidden term in a line doc comment.
pub const DOC_WORDING: &str = "DOC_WORDING";
/// A British form in Markdown prose or a Rust or Slint string.
pub const BRITISH_FORM: &str = "BRITISH_FORM";
/// A retired name in comments, strings or documents.
pub const FORBIDDEN_NAME: &str = "FORBIDDEN_NAME";
/// A work item reference in prose or a Rust function name.
pub const WORK_ITEM_ID: &str = "WORK_ITEM_ID";
/// Implementation history in comments or documents.
pub const HISTORY: &str = "HISTORY";
/// Invalid UTF-8, a byte order mark, a carriage return without a line feed, or mixed line
/// endings.
pub const ENCODING: &str = "ENCODING";
/// A package manifest without `[lints] workspace = true`.
pub const LINTS_TABLE: &str = "LINTS_TABLE";
/// A Rust thread start through a bare, builder, or scoped call.
pub const THREAD_START: &str = "THREAD_START";
/// A color written directly in a Slint value.
pub const COLOR_LITERAL: &str = "COLOR_LITERAL";
/// A text that calls the Gem Cut Studio export unfinished.
pub const FINISHED_EXPORT: &str = "FINISHED_EXPORT";
/// A bare `thread::spawn` in code.
pub const THREAD_SPAWN: &str = "THREAD_SPAWN";
/// A `.rs` file in a scanned directory that no module declaration reaches.
pub const UNWIRED_FILE: &str = "UNWIRED_FILE";
/// A `path` attribute on a module in code: `#[path = ".."]` or `cfg_attr(.., path = "..")`.
pub const PATH_ATTRIBUTE: &str = "PATH_ATTRIBUTE";

/// A WGSL function over [`MAX_FUNCTION_LINES`] code lines.
pub const FUNCTION_LENGTH: &str = "FUNCTION_LENGTH";

/// The longest file, in lines.
pub const MAX_FILE_LINES: usize = 800;
/// The longest WGSL function, in code lines.
pub const MAX_FUNCTION_LINES: usize = 100;

/// One breach of a rule.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Breach {
    /// Path relative to the scan base, with `/` as separator.
    pub path: String,
    /// One-based line.
    pub line: usize,
    /// One of the rule constants ([`LINT_ATTRIBUTE`] and the others).
    pub rule: &'static str,
    /// The trimmed text of the line (for [`FILE_LENGTH`] the line count; for [`ENCODING`] the
    /// kind of fault).
    pub text: String,
    /// For [`WORDING`], the forbidden forms found on the line, lower case, each word of a
    /// phrase separated by one space. For [`SPELLING`], the words of the line that hold the
    /// spelling, as written. For [`FINISHED_EXPORT`], the word of doubt. Empty for every other
    /// rule.
    pub words: Vec<String>,
}

impl fmt::Display for Breach {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {}: {}",
            self.path, self.line, self.rule, self.text
        )
    }
}

/// One breach that a caller keeps on purpose: one entry covers exactly one breach, so a file
/// with two breaches of the same text needs two entries.
#[derive(Clone, Copy, Debug)]
pub struct Allow {
    /// Path of the file, as in [`Breach::path`].
    pub path: &'static str,
    /// The rule constant.
    pub rule: &'static str,
    /// The exact text of the breach ([`Breach::text`]).
    pub text: &'static str,
    /// Why the breach is right. Must not be empty.
    pub reason: &'static str,
}

impl Allow {
    fn matches(&self, breach: &Breach) -> bool {
        self.path == breach.path && self.rule == breach.rule && self.text == breach.text
    }
}

/// One file and one term that a caller keeps on purpose.
///
/// The entry covers its term in every breach of `rule` in `path`, however many there are (a
/// physics module whose docs name its subject on every page, a test-data file).
///
/// The term is matched in any case, with white space and hyphens read as one space. For
/// [`WORDING`] it covers a forbidden word found on a line when the word is the term, or, for a
/// term that starts with one of [`FORBIDDEN_STEMS`], when the word starts with the term. For
/// [`SPELLING`] the term names the key or identifier that keeps the spelling (without white
/// space): it covers the spelling inside an occurrence of the term that is not part of a longer
/// identifier (letters, digits, `_`, `-`). For both rules a line is covered only when every
/// occurrence on it is covered by some entry of the file. For any other rule the entry covers a
/// breach whose line text contains the term. An entry that covers nothing is a failure, like a
/// per-line [`Allow`], so it cannot go stale.
#[derive(Clone, Copy, Debug)]
pub struct AllowFile {
    /// Path of the file, as in [`Breach::path`].
    pub path: &'static str,
    /// The rule constant.
    pub rule: &'static str,
    /// The term the entry allows.
    pub term: &'static str,
    /// Why every hit of the term in this file is right (the module or the feature gate). Must
    /// not be empty.
    pub reason: &'static str,
}

fn flat_lower(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut gap = false;
    for ch in text.chars().map(|ch| ch.to_ascii_lowercase()) {
        if ch.is_ascii_whitespace() || ch == '-' {
            if !gap {
                out.push(' ');
            }
            gap = true;
        } else {
            out.push(ch);
            gap = false;
        }
    }
    out
}

impl AllowFile {
    fn applies_to(&self, breach: &Breach) -> bool {
        self.path == breach.path && self.rule == breach.rule
    }

    /// Whether the term allows this forbidden word form of a wording breach.
    fn covers_word(&self, form: &str) -> bool {
        let term = flat_lower(self.term);
        form == term
            || (FORBIDDEN_STEMS.iter().any(|stem| term.starts_with(stem))
                && form.starts_with(&term))
    }

    /// Whether the term allows the spelling that starts at byte `at` of `word`.
    fn covers_spelling(&self, word: &str, at: usize) -> bool {
        let word = word.to_ascii_lowercase();
        let term = self.term.to_ascii_lowercase();
        word.match_indices(&term).any(|(start, _)| {
            let end = start + term.len();
            start <= at
                && at + FORBIDDEN_SPELLING.len() <= end
                && !joins(word[..start].chars().next_back(), term.chars().next())
                && !joins(term.chars().next_back(), word[end..].chars().next())
        })
    }
}

/// Whether two neighbouring characters belong to one identifier.
fn joins(left: Option<char>, right: Option<char>) -> bool {
    let part = |ch: Option<char>| ch.is_some_and(|ch| ch.is_alphanumeric() || "_-".contains(ch));
    part(left) && part(right)
}

/// Marks every entry of `breach`'s file that `allows` it, and tells whether there was one.
fn mark_entries(
    breach: &Breach,
    entries: &[AllowFile],
    used: &mut [bool],
    allows: impl Fn(&AllowFile) -> bool,
) -> bool {
    let mut covered = false;
    for (entry, flag) in entries.iter().zip(used.iter_mut()) {
        if entry.applies_to(breach) && allows(entry) {
            *flag = true;
            covered = true;
        }
    }
    covered
}

/// Whether the file entries cover `breach`; every entry that takes part is marked in `used`.
///
/// A wording or spelling breach needs every occurrence covered, so an entry for one term or
/// key never hides a second word on the same line.
fn covered_by_files(breach: &Breach, entries: &[AllowFile], used: &mut [bool]) -> bool {
    if matches!(breach.rule, WORDING | DOC_WORDING) {
        let mut all = !breach.words.is_empty();
        for word in &breach.words {
            all &= mark_entries(breach, entries, used, |entry| entry.covers_word(word));
        }
        all
    } else if breach.rule == SPELLING {
        let mut all = !breach.words.is_empty();
        for word in &breach.words {
            for (at, _) in word.to_ascii_lowercase().match_indices(FORBIDDEN_SPELLING) {
                all &= mark_entries(breach, entries, used, |entry| {
                    entry.covers_spelling(word, at)
                });
            }
        }
        all
    } else {
        let line = flat_lower(&breach.text);
        mark_entries(breach, entries, used, |entry| {
            line.contains(&flat_lower(entry.term))
        })
    }
}

/// Every problem that remains after the allow list is applied.
///
/// An entry is used up by the first breach it matches, so N breaches with the same path, rule
/// and text need N entries. The problems are the breaches no free entry covers (sorted), then
/// the entries without a reason and the entries that match no breach.
#[must_use]
pub fn evaluate(breaches: &[Breach], allow: &[Allow]) -> Vec<String> {
    evaluate_with_files(breaches, allow, &[])
}

/// [`evaluate`] with file-scope entries.
///
/// A breach no free per-line entry covers is covered by a matching [`AllowFile`]. A file entry
/// may cover any number of breaches but must cover at least one, and needs a reason.
#[must_use]
pub fn evaluate_with_files(
    breaches: &[Breach],
    allow: &[Allow],
    file_allow: &[AllowFile],
) -> Vec<String> {
    let (open, entries) = uncovered(breaches, allow, file_allow);
    open.iter().map(ToString::to_string).chain(entries).collect()
}

/// Returns uncovered breaches and problems with the entries, in separate lists.
#[must_use]
pub fn uncovered(
    breaches: &[Breach],
    allow: &[Allow],
    file_allow: &[AllowFile],
) -> (Vec<Breach>, Vec<String>) {
    let mut used = vec![false; allow.len()];
    let mut file_used = vec![false; file_allow.len()];
    let mut open: Vec<&Breach> = Vec::new();
    for breach in breaches {
        let free = allow
            .iter()
            .zip(used.iter_mut())
            .find(|(entry, flag)| !**flag && entry.matches(breach));
        if let Some((_, flag)) = free {
            *flag = true;
            continue;
        }
        if !covered_by_files(breach, file_allow, &mut file_used) {
            open.push(breach);
        }
    }
    open.sort();
    let mut problems = Vec::new();
    for (entry, flag) in file_allow.iter().zip(file_used) {
        let name = format!(
            "{}: {}: {} (file scope)",
            entry.path, entry.rule, entry.term
        );
        if entry.reason.trim().is_empty() {
            problems.push(format!("allow-list entry without a reason: {name}"));
        }
        if !flag {
            problems.push(format!("allow-list entry matches no breach: {name}"));
        }
    }
    for (entry, flag) in allow.iter().zip(used) {
        let name = format!("{}: {}: {}", entry.path, entry.rule, entry.text);
        if entry.reason.trim().is_empty() {
            problems.push(format!("allow-list entry without a reason: {name}"));
        }
        if !flag {
            problems.push(format!("allow-list entry matches no breach: {name}"));
        }
    }
    (open.into_iter().cloned().collect(), problems)
}

/// Fails with the full list of problems left by [`evaluate`].
///
/// # Panics
///
/// When any breach is not covered by the allow list, or an entry is unused or has no reason.
pub fn assert_breaches_allowed(breaches: &[Breach], allow: &[Allow]) {
    let problems = evaluate(breaches, allow);
    assert!(
        problems.is_empty(),
        "{} rules problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// [`assert_breaches_allowed`] with file-scope entries ([`AllowFile`]).
///
/// # Panics
///
/// As [`assert_breaches_allowed`]; also for a file entry that covers no breach.
pub fn assert_breaches_allowed_in_files(
    breaches: &[Breach],
    allow: &[Allow],
    file_allow: &[AllowFile],
) {
    let problems = evaluate_with_files(breaches, allow, file_allow);
    assert!(
        problems.is_empty(),
        "{} rules problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// Checks the roots of `scan` and fails with every breach the allow list does not cover.
///
/// # Panics
///
/// On a breach, on an unused or reasonless allow-list entry, and when a root cannot be read.
pub fn assert_clean(scan: &Scan, allow: &[Allow]) {
    let breaches = match scan.check() {
        Ok(breaches) => breaches,
        Err(err) => panic!("rules check cannot read {}: {err}", scan.base().display()),
    };
    assert_breaches_allowed(&breaches, allow);
}

/// [`assert_clean`] for the standard crate roots ([`Scan::standard`]) below `base`; pass
/// `Path::new(env!("CARGO_MANIFEST_DIR"))`.
///
/// # Panics
///
/// As [`assert_clean`].
pub fn assert_crate_clean(base: &Path, allow: &[Allow]) {
    assert_clean(&Scan::standard(base), allow);
}

/// Fails when a source file of the crate at `base` names a module file with a `path` attribute.
///
/// The scan is [`Scan::standard`] plus `extra_dirs` (folders the standard roots leave out, such
/// as a build crate next to the build script). A scan that reads no `.rs` file is a failure
/// too, so a wrong `base` cannot pass. [`path_attribute_test!`] is the `#[test]` of a crate
/// that calls it.
///
/// # Panics
///
/// On a breach (the message names the crate folder, the file and the line), when a root cannot
/// be read, and when no `.rs` file is found.
pub fn assert_no_path_attributes(base: &Path, extra_dirs: &[&str]) {
    let mut scan = Scan::standard(base);
    for dir in extra_dirs {
        scan = scan.dir(dir);
    }
    let files = scan
        .walk()
        .unwrap_or_else(|err| panic!("rules check cannot read {}: {err}", base.display()));
    assert!(
        files.iter().any(|file| Path::new(&file.path)
            .extension()
            .is_some_and(|ext| ext == "rs")),
        "no source file found below {}",
        base.display()
    );
    let breaches: Vec<String> = scan
        .check()
        .unwrap_or_else(|err| panic!("rules check cannot read {}: {err}", base.display()))
        .iter()
        .filter(|breach| breach.rule == PATH_ATTRIBUTE)
        .map(ToString::to_string)
        .collect();
    assert!(
        breaches.is_empty(),
        "modules of {} are declared with a path attribute:\n{}",
        base.display(),
        breaches.join("\n")
    );
}

/// Declares the `#[test]` that runs [`assert_no_path_attributes`] on the calling crate.
///
/// The arguments are the test name and then the extra folders to scan, if any. The workspace
/// test of this crate requires one such invocation, at the top level of an enabled test target,
/// for every member.
#[macro_export]
macro_rules! path_attribute_test {
    ($name:ident $(, $extra:literal)*) => {
        #[test]
        fn $name() {
            $crate::assert_no_path_attributes(
                ::std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
                &[$($extra),*],
            );
        }
    };
}

/// Every breach of the standard crate roots below `base`, sorted.
///
/// # Errors
///
/// Fails when a file or directory cannot be read.
pub fn check_crate(base: &Path) -> std::io::Result<Vec<Breach>> {
    Scan::standard(base).check()
}
