//! Rules about the Ray-Traced CPU test files themselves. Declared from `whitted/mod.rs`.
//! The files are read from the folder at test time, not from a hand-kept list.

use std::{
    collections::BTreeSet,
    ops::Range,
    path::{Path, PathBuf},
};

const FORBIDDEN: [&str; 4] = ["#[ignore", "println!(", "eprintln!(", "dbg!("];

/// This scanner, by its path below the engine folder: it names the forbidden words.
const SCANNER: &str = "tests_hygiene.rs";

/// The folder of the Ray-Traced CPU engine.
fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/whitted")
}

/// Every `.rs` file below `dir`, as (path relative to the walk's root with `/`, text).
fn read_folder(dir: &Path, prefix: &str, found: &mut Vec<(String, String)>) {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("the engine folder is readable")
        .map(|entry| entry.expect("a folder entry").path())
        .collect();
    paths.sort();
    for path in paths {
        let name = path
            .file_name()
            .expect("a file name")
            .to_string_lossy()
            .into_owned();
        let relative = format!("{prefix}{name}");
        if path.is_dir() {
            read_folder(&path, &format!("{relative}/"), found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = std::fs::read_to_string(&path).expect("a UTF-8 source file");
            found.push((relative, text));
        }
    }
}

/// The source files below `root`.
fn sources(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    read_folder(root, "", &mut found);
    found
}

/// Whether the whole file is test code: it, or a folder above it, is named as a test module
/// (`tests`, `tests_*`, `*_tests`), so `tint/tests.rs` and a child of a `tests` folder are.
fn is_test_file(relative: &str) -> bool {
    relative.split('/').any(|part| {
        let stem = part.strip_suffix(".rs").unwrap_or(part);
        stem == "tests" || stem.starts_with("tests_") || stem.ends_with("_tests")
    })
}

/// The index just past the closing `quote` of a literal whose text starts at `from`.
fn quoted_end(chars: &[char], from: usize, quote: char) -> usize {
    let mut at = from;
    while at < chars.len() {
        if chars[at] == '\\' {
            at += 2;
        } else if chars[at] == quote {
            return at + 1;
        } else {
            at += 1;
        }
    }
    chars.len()
}

/// The end of the block comment that opens at `from`; block comments nest.
fn comment_end(chars: &[char], from: usize) -> usize {
    let mut depth = 0_usize;
    let mut at = from;
    while at < chars.len() {
        match (chars[at], chars.get(at + 1)) {
            ('/', Some('*')) => {
                depth += 1;
                at += 2;
            }
            ('*', Some('/')) => {
                depth = depth.saturating_sub(1);
                at += 2;
                if depth == 0 {
                    return at;
                }
            }
            _ => at += 1,
        }
    }
    chars.len()
}

/// Whether `c` can be part of an identifier.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The end of the raw string whose `r` is at `at`, `None` when no raw string starts there.
fn raw_string_end(chars: &[char], at: usize) -> Option<usize> {
    let word_before = |back: usize| at >= back && is_word(chars[at - back]);
    let prefixed = word_before(1) && matches!(chars[at - 1], 'b' | 'c') && !word_before(2);
    if word_before(1) && !prefixed {
        return None;
    }
    let hashes = chars[at + 1..].iter().take_while(|&&c| c == '#').count();
    let mut from = at + 1 + hashes;
    if chars.get(from) != Some(&'"') {
        return None;
    }
    from += 1;
    while from < chars.len() {
        if chars[from] == '"'
            && chars[from + 1..].iter().take_while(|&&c| c == '#').count() >= hashes
        {
            return Some(from + 1 + hashes);
        }
        from += 1;
    }
    Some(chars.len())
}

/// The end of the comment or literal that starts at `at`, `None` for code.
fn not_code_end(chars: &[char], at: usize) -> Option<usize> {
    let next = |step: usize| chars.get(at + step).copied();
    match chars[at] {
        '/' if next(1) == Some('/') => Some(
            chars[at..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(chars.len(), |found| at + found),
        ),
        '/' if next(1) == Some('*') => Some(comment_end(chars, at)),
        '"' => Some(quoted_end(chars, at + 1, '"')),
        'r' => raw_string_end(chars, at),
        // A character literal; anything else after `'` is a lifetime.
        '\'' if next(1) == Some('\\') => Some(quoted_end(chars, at + 1, '\'')),
        '\'' if next(2) == Some('\'') => Some(at + 3),
        _ => None,
    }
}

/// `text` with comments and string and character literals replaced by spaces. Line breaks stay,
/// so line numbers hold.
fn code_only(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        if let Some(end) = not_code_end(&chars, at) {
            let end = end.min(chars.len());
            out.extend(
                chars[at..end]
                    .iter()
                    .map(|&c| if c == '\n' { '\n' } else { ' ' }),
            );
            at = end;
        } else {
            out.push(chars[at]);
            at += 1;
        }
    }
    out
}

/// The end of the item that starts at `from`: its closing brace, or the `;` that ends an item
/// without a body.
fn item_end(code: &str, from: usize) -> usize {
    let (mut braces, mut groups) = (0_usize, 0_usize);
    for (at, c) in code[from..].char_indices() {
        match c {
            '{' => braces += 1,
            '}' => {
                braces = braces.saturating_sub(1);
                if braces == 0 {
                    return from + at + 1;
                }
            }
            '(' | '[' => groups += 1,
            ')' | ']' => groups = groups.saturating_sub(1),
            ';' if braces == 0 && groups == 0 => return from + at + 1,
            _ => {}
        }
    }
    code.len()
}

/// The byte ranges of `code` (see [`code_only`]) that are test code: the whole text of a test
/// file, else every item under a test attribute.
fn test_spans(relative: &str, code: &str) -> Vec<Range<usize>> {
    if is_test_file(relative) {
        return std::iter::once(0..code.len()).collect();
    }
    ["#[cfg(test)]", "#[cfg(all(test", "#[test]"]
        .iter()
        .flat_map(|marker| code.match_indices(marker))
        .map(|(at, _)| at..item_end(code, at))
        .collect()
}

/// One entry per line of test code that holds a forbidden pattern, in line order.
fn offences(relative: &str, text: &str) -> Vec<String> {
    if relative == SCANNER {
        return Vec::new();
    }
    let code = code_only(text);
    let spans = test_spans(relative, &code);
    let mut found = BTreeSet::new();
    for forbidden in FORBIDDEN {
        for (at, _) in code.match_indices(forbidden) {
            // `println!(` inside `eprintln!(` is the other pattern.
            let inside_a_word =
                !forbidden.starts_with('#') && code[..at].chars().next_back().is_some_and(is_word);
            if !inside_a_word && spans.iter().any(|span| span.contains(&at)) {
                found.insert((code[..at].matches('\n').count() + 1, forbidden));
            }
        }
    }
    found
        .into_iter()
        .map(|(line, forbidden)| format!("{relative}:{line} contains `{forbidden}`"))
        .collect()
}

/// The offences of every source file below `root`.
fn scan(root: &Path) -> Vec<String> {
    sources(root)
        .iter()
        .flat_map(|(relative, text)| offences(relative, text))
        .collect()
}

/// The names of the `#[cfg(test)] mod <name>;` lines of `text`.
fn declared_test_modules(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    lines
        .windows(2)
        .filter(|pair| pair[0].trim() == "#[cfg(test)]")
        .filter_map(|pair| {
            pair[1]
                .trim()
                .strip_prefix("mod ")
                .and_then(|rest| rest.strip_suffix(';'))
                .map(str::to_owned)
        })
        .collect()
}

/// The folder, relative to the engine folder, that holds the child modules of `relative`.
fn children_of(relative: &str) -> String {
    if relative == "mod.rs" {
        return String::new();
    }
    let stem = relative.strip_suffix(".rs").unwrap_or(relative);
    format!("{}/", stem.strip_suffix("/mod").unwrap_or(stem))
}

/// No Ray-Traced frame test is parked behind an ignore attribute or only prints a value
/// (`pinned_tiny_frame` pinned nothing: ignored, Windows-only, ending in a print with no
/// assertion). A test of these files asserts, or it is not there.
#[test]
fn no_ray_traced_test_is_ignored_or_ends_in_a_print() {
    let files = sources(&folder());
    let scanned = files
        .iter()
        .filter(|(relative, text)| !test_spans(relative, &code_only(text)).is_empty())
        .count();
    assert!(scanned >= 13, "the walk found only {scanned} test files");
    assert_eq!(scan(&folder()), [] as [String; 0]);
}

/// Every test module any file declares is read as a whole test file, the nested
/// `tint/tests.rs` and `zoned_tint/tests.rs` among them.
#[test]
fn the_hygiene_scan_sees_every_test_module() {
    let files = sources(&folder());
    let mut declared = Vec::new();
    for (relative, text) in &files {
        for name in declared_test_modules(text) {
            let base = children_of(relative);
            let candidates = [format!("{base}{name}.rs"), format!("{base}{name}/mod.rs")];
            let file = candidates
                .iter()
                .find(|candidate| files.iter().any(|(found, _)| found == *candidate))
                .unwrap_or_else(|| panic!("`mod {name};` of {relative} has no file"));
            assert!(
                is_test_file(file),
                "{file} is declared as a test module but is not scanned as one"
            );
            declared.push(file.clone());
        }
    }
    for nested in [
        "tint/tests.rs",
        "zoned_tint/tests.rs",
        "tests_frost.rs",
        "decline_tests.rs",
        "fma_twin_tests.rs",
    ] {
        assert!(declared.iter().any(|file| file == nested), "{declared:?}");
    }
}

/// A folder below the temporary directory that is removed when the test ends.
struct Tree(PathBuf);

impl Tree {
    fn new(files: &[(&str, &str)]) -> Self {
        let root =
            std::env::temp_dir().join(format!("pleochroma-whitted-hygiene-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tree = Self(root);
        for (relative, text) in files {
            tree.write(relative, text);
        }
        tree
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.0.join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent folder")).expect("a folder");
        std::fs::write(path, text).expect("a source file");
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The walk names the right file and line in a nested test module. A walk that knows test
/// files by their basename's prefix or suffix only, or that reads only the top folder, misses
/// `tint/tests.rs`, `zoned_tint/tests.rs` and the child of a `tests` folder.
#[test]
fn nested_test_modules_are_scanned_and_quoted_code_is_not() {
    const CLEAN: &str = "#[test]\nfn a() {\n    assert!(true);\n}\n";
    // Production code may print; comments and literals only name the forbidden words.
    const PRODUCTION: &str = "//! `dbg!(x)` and #[ignore]\n/* println!( /* nested */ dbg!( */\n\
        fn p<'a>(_: &'a str) {\n    eprintln!(\"#[ignore] dbg!(\");\n    let _ = (r#\"dbg!(\"#, b'\"');\n}\n\
        #[cfg(test)]\nmod tests;\n";
    let clean = [
        ("mod.rs", PRODUCTION),
        ("tint.rs", PRODUCTION),
        ("tint/tests.rs", CLEAN),
        ("tint/tests/child.rs", CLEAN),
        ("zoned_tint/tests.rs", CLEAN),
        ("tests_a.rs", CLEAN),
        ("b_tests.rs", CLEAN),
    ];
    let tree = Tree::new(&clean);
    assert_eq!(scan(&tree.0), [] as [String; 0]);
    for (relative, text, expected) in [
        (
            "tint/tests.rs",
            "#[test]\n#[ignore = \"slow\"]\nfn a() {}\n",
            "tint/tests.rs:2 contains `#[ignore`",
        ),
        (
            "zoned_tint/tests.rs",
            "#[test]\nfn a() {\n    dbg!(1);\n}\n",
            "zoned_tint/tests.rs:3 contains `dbg!(`",
        ),
        (
            "tint/tests/child.rs",
            "fn helper() {\n    eprintln!(\"x\");\n}\n",
            "tint/tests/child.rs:2 contains `eprintln!(`",
        ),
        (
            "tint.rs",
            "fn p() {\n    println!();\n}\n#[cfg(test)]\nmod inline {\n    fn b() {\n        println!();\n    }\n}\n",
            "tint.rs:7 contains `println!(`",
        ),
    ] {
        tree.write(relative, text);
        assert_eq!(scan(&tree.0), [expected.to_owned()], "{relative}");
        let original = clean
            .iter()
            .find(|(name, _)| *name == relative)
            .expect("a seeded file")
            .1;
        tree.write(relative, original);
        assert_eq!(scan(&tree.0), [] as [String; 0], "{relative} restored");
    }
}
