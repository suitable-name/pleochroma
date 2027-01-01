//! The thread rule of the worker: one way to start a thread.
//!
//! The shared rule `THREAD_SPAWN` finds a bare `thread::spawn(..)` in `src`, `tests`, `examples`
//! and `build.rs`. This rule adds the forms it cannot see:
//!
//! - an import of `spawn` from `std::thread` (`use std::thread::spawn;`, `use std::thread::{self,
//!   spawn};`, a glob), and every bare `spawn(..)` call in a file that has such an import;
//! - `std::thread::Builder`, as a path (`thread::Builder::new()`) or as an import, anywhere
//!   except `src/blocks/thread_start.rs`, the one file that starts threads. Everything else
//!   starts a thread with `crate::blocks::thread_start` (`spawn_named`, a `ThreadStarter`).
//!
//! A scoped thread of the shipped code starts through `blocks::thread_start` or
//! `pleochroma::share_out`; both report a refusal. The second rule, `shipped_starts`, reads the
//! shipped code for that; tests may start scoped threads as they like.
//! There is no allow list for these rules: they must end clean.

use std::path::Path;

use pleochroma_rules::{
    Breach, SourceFile, SourceText, code_view, production_files, thread_starts,
};

use super::{Sample, assert_samples, breach, walked};

/// The rule name of the forms above.
pub const THREAD_START: &str = "THREAD_START";

/// The one file that may name `std::thread::Builder`.
const THREAD_START_FILE: &str = "src/blocks/thread_start.rs";

/// A word or a punctuation token of the code, with its line.
struct Tok<'a> {
    text: &'a str,
    line: usize,
}

/// The tokens of `code` (comments and string contents are already blanked): words, `::` and
/// single ASCII punctuation characters.
fn tokens(code: &str) -> Vec<Tok<'_>> {
    let bytes = code.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = Vec::new();
    let (mut at, mut line) = (0, 1);
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b'\n' {
            line += 1;
            at += 1;
        } else if byte.is_ascii_whitespace() || byte >= 0x80 {
            at += 1;
        } else if word(byte) {
            let start = at;
            while at < bytes.len() && word(bytes[at]) {
                at += 1;
            }
            out.push(Tok {
                text: &code[start..at],
                line,
            });
        } else if byte == b':' && bytes.get(at + 1) == Some(&b':') {
            out.push(Tok {
                text: &code[at..at + 2],
                line,
            });
            at += 2;
        } else {
            out.push(Tok {
                text: &code[at..=at],
                line,
            });
            at += 1;
        }
    }
    out
}

/// The token ranges of the `use` declarations (without the closing semicolon).
fn use_statements<'a>(toks: &'a [Tok<'a>]) -> Vec<&'a [Tok<'a>]> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < toks.len() {
        if toks[at].text == "use" {
            let end = toks[at..]
                .iter()
                .position(|tok| tok.text == ";")
                .map_or(toks.len(), |found| at + found);
            out.push(&toks[at..end]);
            at = end;
        }
        at += 1;
    }
    out
}

/// The line where a `use` declaration brings `name` in from `thread`, a glob counting for
/// every name.
fn thread_import(statement: &[Tok<'_>], name: &str) -> Option<usize> {
    let from = statement.iter().position(|tok| tok.text == "thread")?;
    let rest = &statement[from + 1..];
    if let [colons, star, ..] = rest
        && colons.text == "::"
        && star.text == "*"
    {
        return Some(star.line);
    }
    rest.iter().find(|tok| tok.text == name).map(|tok| tok.line)
}

/// The breaches of the thread rule in one `.rs` file: the lines named in the module doc.
pub fn thread_breaches(path: &str, text: &str) -> Vec<Breach> {
    if !Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
    {
        return Vec::new();
    }
    let code = code_view(path, text);
    let toks = tokens(&code);
    let may_build = path == THREAD_START_FILE;
    let mut lines: Vec<usize> = Vec::new();
    let mut spawn_imported = false;
    for statement in use_statements(&toks) {
        if let Some(line) = thread_import(statement, "spawn") {
            spawn_imported = true;
            lines.push(line);
        }
        if !may_build && let Some(line) = thread_import(statement, "Builder") {
            lines.push(line);
        }
    }
    for (at, tok) in toks.iter().enumerate() {
        let before = at.checked_sub(1).map(|index| toks[index].text);
        let called = toks.get(at + 1).is_some_and(|next| next.text == "(");
        let builder_path = tok.text == "Builder"
            && at >= 2
            && toks[at - 1].text == "::"
            && toks[at - 2].text == "thread";
        let bare_call = spawn_imported
            && tok.text == "spawn"
            && called
            && !matches!(before, Some("." | "::" | "fn"));
        if (builder_path && !may_build) || bare_call {
            lines.push(tok.line);
        }
    }
    lines.sort_unstable();
    lines.dedup();
    let raw: Vec<&str> = text.lines().collect();
    lines
        .into_iter()
        .map(|line| {
            breach(
                path,
                line,
                THREAD_START,
                raw.get(line - 1).copied().unwrap_or(""),
            )
        })
        .collect()
}

/// The thread starts of the shipped code that do not go through `blocks/thread_start.rs`.
fn shipped_starts(files: &[SourceFile]) -> Vec<Breach> {
    files
        .iter()
        .filter(|file| file.path != THREAD_START_FILE)
        .filter_map(|file| SourceText::new(&file.path, file.text()?))
        .flat_map(|source| thread_starts(&source.without_test_items(&["test-support"])))
        .collect()
}

#[test]
fn no_shipped_thread_start_panics_when_it_is_refused() {
    let files = production_files(Path::new(env!("CARGO_MANIFEST_DIR")), &["test-support"])
        .expect("the shipped files");
    assert!(files.len() > 100, "only {} files were read", files.len());
    assert_eq!(shipped_starts(&files), [] as [Breach; 0]);

    let sample = |path: &str, text: &str| {
        shipped_starts(&[SourceFile::new(path.to_owned(), text.as_bytes().to_vec())]).len()
    };
    let scoped = "fn f() { thread::scope(|s| { s.spawn(|| {}); }); }";
    assert_eq!(sample("src/a.rs", scoped), 1);
    assert_eq!(
        sample("src/a.rs", &format!("#[cfg(test)]\nmod tests {{ {scoped} }}")),
        0
    );
    assert_eq!(
        sample("src/a.rs", "fn f() { Command::new(\"x\").spawn(); }"),
        0
    );
    assert_eq!(
        sample(THREAD_START_FILE, "fn f(s: &Scope) { b.spawn_scoped(s, g); }"),
        0
    );
    assert_eq!(
        sample("src/a.rs", "fn f() { starter.start_scoped(scope, \"n\", g); }"),
        0
    );
}

#[test]
fn thread_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        ("src/a.rs", "use std::thread::spawn;"),
        ("src/a.rs", "use std::thread::{self, spawn};"),
        ("src/a.rs", "use std::thread::{\n    self,\n    spawn,\n};"),
        ("src/a.rs", "use std::{sync::Arc, thread::spawn};"),
        ("src/a.rs", "use std::thread::*;"),
        (
            "tests/a.rs",
            "use std::thread::spawn;\nfn f() { spawn(|| {}); }",
        ),
        (
            "src/a.rs",
            "fn f() { std::thread::Builder::new().name(n).spawn(f); }",
        ),
        (
            "src/a.rs",
            "use std::thread;\nfn f() { thread::Builder::new(); }",
        ),
        ("src/a.rs", "use std::thread::Builder;"),
        ("src/a.rs", "use std::thread::{self, Builder};"),
        (
            "examples/a.rs",
            "fn f() { let b: std::thread::Builder = todo!(); }",
        ),
        ("build.rs", "fn main() { std::thread::Builder::new(); }"),
        (
            "src/blocks/thread_start_other.rs",
            "use std::thread::Builder;",
        ),
        ("src/blocks/thread_start.rs", "use std::thread::spawn;"),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "src/a.rs",
            "fn f() { thread::scope(|s| { s.spawn(|| {}); }); }",
        ),
        ("src/a.rs", "use std::thread::{self, JoinHandle};"),
        (
            "src/a.rs",
            "use crate::blocks::thread_start::{ThreadStarter, spawn_named};\nfn f() { spawn_named(\"n\", || {}); }",
        ),
        ("src/a.rs", "fn spawn() {}\nfn g() { spawn(); }"),
        ("src/a.rs", "use other::spawn;\nfn g() { spawn(1); }"),
        ("src/a.rs", "fn f(b: Builder) { b.spawn(1); }"),
        ("src/a.rs", "// thread::Builder::new()\nfn f() {}"),
        ("src/a.rs", "/// use std::thread::spawn;\nfn f() {}"),
        ("src/a.rs", "const S: &str = \"std::thread::Builder\";"),
        ("src/a.rs", "impl W { fn spawn(&self) { self.spawn(); } }"),
        (
            "src/blocks/thread_start.rs",
            "use std::thread::{Builder, JoinHandle};",
        ),
        (
            "src/blocks/thread_start.rs",
            "fn f() { std::thread::Builder::new(); }",
        ),
        ("Cargo.toml", "std::thread::Builder"),
    ];
    assert_samples("thread rule", thread_breaches, positives, negatives);
}

#[test]
fn thread_rule_reports_the_line_of_the_word() {
    let found = thread_breaches(
        "src/a.rs",
        "use std::thread::{\n    self,\n    spawn,\n};\n",
    );
    assert_eq!(found.iter().map(|b| b.line).collect::<Vec<_>>(), [3]);
    assert!(found.iter().all(|b| b.rule == THREAD_START));
    let both = thread_breaches(
        "src/a.rs",
        "use std::thread::spawn;\nfn f() {\n    spawn(f);\n}\n",
    );
    assert_eq!(both.iter().map(|b| b.line).collect::<Vec<_>>(), [1, 3]);
}

#[test]
fn the_exemption_of_the_thread_start_file_is_live() {
    let files = walked();
    let file = files
        .iter()
        .find(|file| file.path == THREAD_START_FILE)
        .expect("src/blocks/thread_start.rs is walked");
    let text = file.text().expect("thread_start.rs is valid UTF-8");
    assert!(
        thread_breaches(THREAD_START_FILE, text).is_empty(),
        "the file that starts threads breaks the thread rule"
    );
    assert!(
        !thread_breaches("src/other.rs", text).is_empty(),
        "thread_start.rs no longer names Builder: the exemption has no use"
    );
}
