//! The `WORKER_GATED_TEST` rule: a `#[cfg(feature = "worker")]` directly on a `#[test]` in
//! `src/control/**` is a breach unless the test names a worker-only production item.
//!
//! The status, the settings and the audit exist in every build, so their tests run in every
//! build. A gate that only exists because the test starts a server through a helper that was
//! worker-only takes the test out of the build without the worker; the helper moves instead
//! (`test_support::args` is built in every build).
//!
//! # What a worker-only production item is
//!
//! Derived, never listed by hand: an item (`fn`, `struct`, `enum`, `type`, `const`, `static`,
//! `trait`) declared right after a worker-only `cfg` in `src/control/**`, a name a worker-gated
//! `use` brings in, a worker-gated `mod`, and the name of every worker-only module tree (see
//! `rules/worker_cfg.rs`). A test whose body holds one of these words needs the worker for a
//! reason of its own.

use std::{collections::BTreeSet, path::Path};

use pleochroma_rules::{Breach, SourceFile};

use super::{Sample, assert_samples, breach, walked, worker_cfg};

/// A worker-gated test that names no worker-only production item.
pub const WORKER_GATED_TEST: &str = "WORKER_GATED_TEST";

/// The words of a line.
fn line_words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
}

/// Whether an attribute line is a `cfg` that holds only when the worker feature is on.
fn gates_on_worker(attribute: &str) -> bool {
    let flat = attribute.replace(' ', "");
    flat.starts_with("#[cfg(")
        && flat.contains("feature=\"worker\"")
        && !flat.contains("not(")
        && !flat.contains("any(")
}

/// The name an item line declares (`fn name`, `const fn name`, `struct name`, ...).
fn declared_name(line: &str) -> Option<&str> {
    let mut words = line_words(line);
    while let Some(word) = words.next() {
        if matches!(
            word,
            "fn" | "struct" | "enum" | "type" | "const" | "static" | "trait"
        ) {
            let next = words.next()?;
            return if next == "fn" {
                words.next()
            } else {
                Some(next)
            };
        }
    }
    None
}

fn is_use(line: &str) -> bool {
    line_words(line).find(|word| !matches!(*word, "pub" | "crate" | "super" | "self" | "in"))
        == Some("use")
}

/// The names a `use` line brings in: those in its braces, else its last path segment.
fn used_names(line: &str) -> impl Iterator<Item = &str> {
    let tail = match (line.find('{'), line.rfind('}')) {
        (Some(open), Some(close)) if open < close => &line[open + 1..close],
        _ => line.trim_end_matches(';').rsplit("::").next().unwrap_or(""),
    };
    line_words(tail).filter(|word| *word != "self")
}

/// The attribute lines right before an item, as (worker-gated, `#[test]`), and the item's line.
struct Item<'a> {
    gated: bool,
    test: bool,
    index: usize,
    line: &'a str,
}

fn items(source: &str) -> Vec<Item<'_>> {
    let mut out = Vec::new();
    let (mut gated, mut test) = (false, false);
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        if trimmed.starts_with("#[") {
            gated |= gates_on_worker(trimmed);
            test |= trimmed.starts_with("#[test]");
            continue;
        }
        if gated || test {
            out.push(Item {
                gated,
                test,
                index,
                line,
            });
        }
        (gated, test) = (false, false);
    }
    out
}

/// The worker-only names a file of `src/control` declares or brings in (see the module doc).
fn gated_names(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in items(text)
        .into_iter()
        .filter(|item| item.gated && !item.test)
    {
        let trimmed = item.line.trim();
        if is_use(trimmed) {
            names.extend(used_names(trimmed).map(str::to_owned));
        } else if let Some(module) = trimmed
            .strip_prefix("mod ")
            .or_else(|| trimmed.strip_prefix("pub mod "))
        {
            names.extend(line_words(module).take(1).map(str::to_owned));
        } else if let Some(name) = declared_name(trimmed) {
            names.insert(name.to_owned());
        }
    }
    names
}

fn is_control_source(path: &str) -> bool {
    path.starts_with("src/control/")
        && Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
}

/// The worker-only names of the whole tree: those of `src/control/**` and the module names of
/// the worker-only trees.
pub fn worker_names(files: &[SourceFile]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for file in files {
        if is_control_source(&file.path)
            && let Some(text) = file.text()
        {
            names.extend(gated_names(text));
        }
    }
    for root in worker_cfg::worker_only_roots(files) {
        let module = root
            .strip_suffix("/mod.rs")
            .or_else(|| root.strip_suffix(".rs"))
            .unwrap_or(&root);
        // Only the modules of the crate root: a nested name (`server`, `scene`) is a common word.
        if let Some(name) = module.strip_prefix("src/")
            && !name.contains('/')
        {
            names.insert(name.to_owned());
        }
    }
    names
}

/// The worker-gated tests of `src/control/**` whose body names no word of `names`.
pub fn gated_test_breaches(path: &str, text: &str, names: &BTreeSet<String>) -> Vec<Breach> {
    if !is_control_source(path) {
        return Vec::new();
    }
    let code = pleochroma_rules::code_view(path, text);
    let code_lines: Vec<&str> = code.lines().collect();
    let mut out = Vec::new();
    for item in items(text)
        .into_iter()
        .filter(|item| item.gated && item.test)
    {
        // Only identifiers in this body count. Strings, comments and later functions
        // must not lend an otherwise independent test a worker-only reference.
        let body = code_lines[item.index..].join("\n");
        let body = body.split_once('{').map_or("", |(_, body)| body);
        let mut depth = 1;
        let end = body.char_indices().find_map(|(at, c)| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(at)
        });
        let names_one =
            line_words(&body[..end.unwrap_or(body.len())]).any(|word| names.contains(word));
        if !names_one {
            out.push(breach(path, item.index + 1, WORKER_GATED_TEST, item.line));
        }
    }
    out
}

fn sample_names() -> BTreeSet<String> {
    ["own_lane", "coordinator"].map(str::to_owned).into()
}

#[test]
fn the_rule_reports_its_samples() {
    let names = sample_names();
    let rule = |path: &str, text: &str| gated_test_breaches(path, text, &names);
    let positives: &[Sample<'_>] = &[
        (
            "src/control/a.rs",
            "#[cfg(feature = \"worker\")]\n#[test]\nfn t() { log(\"coordinator\"); } // own_lane\nfn next() { own_lane(); }\n",
        ),
        (
            "src/control/a.rs",
            "#[cfg(feature = \"worker\")]\n#[test]\nfn t() {\n    let args = insecure_args(db);\n}\n",
        ),
        (
            "src/control/a.rs",
            "mod tests {\n    #[cfg(feature = \"worker\")]\n    #[test]\n    fn t() {\n        status(&handle);\n    }\n}\n",
        ),
        (
            "src/control/a.rs",
            "#[cfg(feature = \"worker\")]\n#[test]\nfn t() {\n    // own_lane is named in a comment only\n}\n",
        ),
        (
            "src/control/a.rs",
            "#[cfg(all(test, feature = \"worker\"))]\n#[test]\nfn t() {}\n",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "src/control/a.rs",
            "#[cfg(feature = \"worker\")]\n#[test]\nfn t() {\n    let row = own_lane(&info);\n}\n",
        ),
        (
            "src/control/a.rs",
            "    #[cfg(feature = \"worker\")]\n    #[test]\n    fn t() {\n        coordinator.stop();\n    }\n",
        ),
        (
            "src/control/a.rs",
            "#[test]\nfn t() {\n    let args = insecure_args(db);\n}\n",
        ),
        (
            "src/control/a.rs",
            "#[cfg(not(feature = \"worker\"))]\n#[test]\nfn t() {}\n",
        ),
        (
            "src/control/a.rs",
            "#[cfg(feature = \"worker\")]\nfn helper() {}\n#[test]\nfn t() {}\n",
        ),
        (
            "src/serve/a.rs",
            "#[cfg(feature = \"worker\")]\n#[test]\nfn t() {}\n",
        ),
    ];
    assert_samples("worker gated test rule", rule, positives, negatives);
}

#[test]
fn the_names_are_read_from_gated_items_uses_and_modules() {
    let text = "#[cfg(feature = \"worker\")]\nmod computers;\n#[cfg(feature = \"worker\")]\npub use render::{capacity, own_lane};\n#[cfg(feature = \"worker\")]\nconst RATE_PIXELS: u32 = 1;\n#[cfg(feature = \"worker\")]\npub const fn gated_const() {}\n#[cfg(feature = \"worker\")]\n#[test]\nfn a_test() {}\nfn plain() {}\n#[cfg(feature = \"gui\")]\nfn other() {}\n";
    let names = gated_names(text);
    for expected in [
        "computers",
        "capacity",
        "own_lane",
        "RATE_PIXELS",
        "gated_const",
    ] {
        assert!(names.contains(expected), "{expected} is missing: {names:?}");
    }
    for unexpected in ["a_test", "plain", "other"] {
        assert!(
            !names.contains(unexpected),
            "{unexpected} is read as worker-only"
        );
    }
}

/// The derivation finds the real names, so a rule that reads an empty set cannot pass the tree
/// by reporting nothing wrongly or everything.
#[test]
fn the_real_tree_names_its_worker_only_items() {
    let names = worker_names(&walked());
    for expected in ["own_lane", "capacity", "coordinator", "jobs"] {
        assert!(names.contains(expected), "{expected} is missing");
    }
    assert!(!names.contains("insecure_args"));
}
