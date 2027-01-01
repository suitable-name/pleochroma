//! The doc comments of the library's local folder link to items that exist and call test code
//! test code, and no test of the import replaces the panic hook.

use std::collections::HashSet;

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::SourceText;

const LOCAL: &str = "src/gui/library/local";
const IMPORT: &str = "src/gui/library/local/import";
/// The words after which a declaration names its item.
const DECLARERS: &[&str] = &[
    "fn", "struct", "enum", "const", "static", "trait", "type", "mod",
];
/// The function only tests run, and the words a doc line naming it holds.
const TEST_ONLY: &str = "import_path";
const MARK: &str = "for tests";

fn is_name(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| !is_name(ch))
        .filter(|word| !word.is_empty())
}

/// Adds the items and enum variants `source` declares to `names`.
fn declare(source: &SourceText, names: &mut HashSet<String>) {
    let code = source.code();
    let mut previous = "";
    for word in words(&code) {
        if DECLARERS.contains(&previous) {
            names.insert(word.to_owned());
        }
        previous = word;
    }
    for (at, _) in code.match_indices("enum ") {
        if let Some((_, body)) = code[at..].split_once('{') {
            declare_variants(body, names);
        }
    }
}

/// Adds the variants of the enum whose text after the opening brace is `body`.
fn declare_variants(body: &str, names: &mut HashSet<String>) {
    let mut depth = 0_usize;
    let mut expected = true;
    let mut name = String::new();
    for ch in body.chars() {
        if depth == 0 && expected && is_name(ch) {
            name.push(ch);
            continue;
        }
        if !name.is_empty() {
            names.insert(std::mem::take(&mut name));
            expected = false;
        }
        match ch {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' if depth == 0 => break,
            '}' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => expected = true,
            _ => {}
        }
    }
    if !name.is_empty() {
        names.insert(name);
    }
}

/// The item a doc link to `path` stands for, when it is one of the app.
fn linked_name(path: &str) -> Option<&str> {
    let path = path.strip_suffix("()").unwrap_or(path);
    let (front, name) = path.rsplit_once("::").unwrap_or(("", path));
    let ours = matches!(front, "" | "Self" | "super" | "crate")
        || front.starts_with("super::")
        || front.starts_with("crate::");
    (ours && !name.is_empty() && name.chars().all(is_name)).then_some(name)
}

/// The names the doc links of `text` stand for.
fn links(text: &str) -> impl Iterator<Item = &str> {
    text.split("[`")
        .skip(1)
        .filter_map(|rest| rest.split_once("`]"))
        .filter_map(|(path, _)| linked_name(path))
}

/// The broken doc lines of `source`, and how many links were looked at.
fn broken(source: &SourceText, names: &HashSet<String>) -> (Vec<String>, usize) {
    let mut found = Vec::new();
    let mut looked_at = 0;
    for comment in source.comments().into_iter().filter(|comment| comment.doc) {
        let at = format!("{}:{}", source.path(), comment.line);
        for name in links(&comment.text) {
            looked_at += 1;
            if !names.contains(name) {
                found.push(format!("{at}: no item is called {name}"));
            }
        }
        if words(&comment.text).any(|word| word == TEST_ONLY) && !comment.text.contains(MARK) {
            found.push(format!("{at}: {TEST_ONLY} is named without \"{MARK}\""));
        }
    }
    (found, looked_at)
}

#[test]
fn the_corrected_sentences_are_what_the_program_does() {
    let mut names = HashSet::new();
    for source in sources("src", "rs") {
        declare(&source, &mut names);
    }
    let mut found = Vec::new();
    let mut looked_at = 0;
    for source in sources(LOCAL, "rs") {
        let (lines, link_count) = broken(&source, &names);
        found.extend(lines);
        looked_at += link_count;
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
    assert!(looked_at >= 20, "only {looked_at} links were looked at");
}

#[test]
fn a_missing_name_and_unmarked_test_code_are_reported() {
    let text = "/// [`missing_name`], [`local::anything`] and `name`.\n\
                /// `import_path` runs a batch.\n\
                /// [`Self::Second`] and `import_path`, for tests.\n\
                enum Kind { First(u8), Second }\n";
    let sample = SourceText::new("m.rs", text).unwrap_or_else(|| panic!("read sample"));
    let mut names = HashSet::new();
    declare(&sample, &mut names);
    assert!(names.contains("First") && names.contains("Second"), "{names:?}");

    let (found, looked_at) = broken(&sample, &names);
    assert_eq!(
        found,
        [
            concat!("m.rs:", "1: no item is called missing_name"),
            concat!("m.rs:", "2: import_path is named without \"for tests\""),
        ]
    );
    assert_eq!(looked_at, 2);
}

#[test]
fn no_test_of_the_import_replaces_the_panic_hook() {
    for source in sources(IMPORT, "rs") {
        let code = source.code();
        let replaced = words(&code).any(|word| word == "take_hook" || word == "set_hook");
        assert!(!replaced, "{}", source.path());
    }
}
