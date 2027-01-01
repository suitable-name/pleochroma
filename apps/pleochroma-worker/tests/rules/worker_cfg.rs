//! The `REDUNDANT_WORKER_CFG` rule: `cfg(feature = "worker")` inside a module tree that is
//! already worker-only says nothing, so it is a breach (the same goes for `cfg(not(..))` and
//! `cfg!(..)` of the feature there: the code is not compiled without it at all).
//!
//! # The worker-only trees
//!
//! They are derived from the gating of the module declarations, never listed by hand: the walk
//! starts at `src/lib.rs`, follows every `mod name;` to its file, and a module whose `mod`
//! declaration is directly preceded by a `#[cfg(..)]` that requires the worker feature
//! (`feature = "worker"` alone or inside `all(..)`, without `not(..)` or `any(..)`) is the root
//! of a worker-only tree: its file and every module below it. At the time of writing these are
//!
//! - from `lib.rs`: `assets`, `coordinator`, `jobs`, `join`, `png_out`, `render_cmd`,
//!   `render_core`, `stream_emit` and `validate`;
//! - from `serve/mod.rs`: `live_render`, `analysis`, `pattern_score`, `ri_range`, `stream_hub`,
//!   `tilt`, `warmup`, `worker_side`, `zoning` and `tests`;
//! - from other module files: the gated children of `serve/connection` (`batch`, `requests`,
//!   `watch`, and the others declared there), `control` (`jobs`, `renders`) and `test_support`
//!   (`compare`, `scene`, `server`, `trace`, `wire`).
//!
//! The test `the_worker_only_trees_follow_the_gating` pins that this list is what the walk
//! finds, and that the ungated modules next to them (`serve/connection` itself, `serve/accept`,
//! `control/status`) are not in it. An inline `mod name { }` and a declaration that is not at
//! the start of its line are not followed (a `#[path]` module cannot occur: the path-attribute
//! rule forbids it); the rule is
//! conservative, it never reports a file that is not surely worker-only.

use std::{collections::BTreeMap, path::Path};

use pleochroma_rules::{Breach, SourceFile, code_view};

use super::breach;

/// A worker feature cfg inside a worker-only module tree.
pub const REDUNDANT_WORKER_CFG: &str = "REDUNDANT_WORKER_CFG";

/// The `.rs` files of `src` with their text.
fn module_texts(files: &[SourceFile]) -> BTreeMap<&str, &str> {
    files
        .iter()
        .filter(|file| {
            file.path.starts_with("src/")
                && Path::new(&file.path)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
        })
        .filter_map(|file| Some((file.path.as_str(), file.text()?)))
        .collect()
}

/// Whether an attribute line is a `cfg` that holds only when the worker feature is on.
fn names_worker_only(attribute: &str) -> bool {
    let flat = attribute.replace(' ', "");
    flat.starts_with("#[cfg(")
        && flat.contains("feature=\"worker\"")
        && !flat.contains("not(")
        && !flat.contains("any(")
}

/// The name of the module that a line declares with `mod name;` (`pub` and `pub(..)` allowed),
/// for a declaration at the start of its line.
fn declared_module(line: &str) -> Option<String> {
    if line.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = match line.strip_prefix("pub") {
        Some(after) => {
            let after = after.trim_start();
            if after.starts_with('(') {
                after[after.find(')')? + 1..].trim_start()
            } else {
                after
            }
        }
        None => line,
    };
    let (name, tail) = rest.strip_prefix("mod ")?.split_once(';')?;
    let name = name.trim();
    let tail = tail.trim();
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    (plain && (tail.is_empty() || tail.starts_with("//"))).then(|| name.to_owned())
}

/// The `mod name;` declarations of a module file with whether each is gated on the worker
/// feature by the attributes right before it.
fn mod_declarations(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut gated = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        if trimmed.starts_with("#[") {
            gated |= names_worker_only(trimmed);
            continue;
        }
        if let Some(name) = declared_module(line) {
            out.push((name, gated));
        }
        gated = false;
    }
    out
}

/// The file of module `name` below `dir`: `dir/name.rs` or `dir/name/mod.rs`.
fn child_file(texts: &BTreeMap<&str, &str>, dir: &str, name: &str) -> Option<String> {
    [format!("{dir}/{name}.rs"), format!("{dir}/{name}/mod.rs")]
        .into_iter()
        .find(|path| texts.contains_key(path.as_str()))
}

/// The folder that holds the child modules of a module file.
fn children_dir(file: &str) -> String {
    file.strip_suffix("/mod.rs")
        .or_else(|| file.strip_suffix(".rs"))
        .unwrap_or(file)
        .to_owned()
}

fn collect_roots(texts: &BTreeMap<&str, &str>, file: &str, dir: &str, roots: &mut Vec<String>) {
    let Some(text) = texts.get(file) else { return };
    for (name, gated) in mod_declarations(text) {
        let Some(child) = child_file(texts, dir, &name) else {
            continue;
        };
        if gated {
            roots.push(child);
        } else {
            let below = children_dir(&child);
            collect_roots(texts, &child, &below, roots);
        }
    }
}

/// The module file of every worker-only tree, sorted (see the module doc).
pub fn worker_only_roots(files: &[SourceFile]) -> Vec<String> {
    let texts = module_texts(files);
    let mut roots = Vec::new();
    collect_roots(&texts, "src/lib.rs", "src", &mut roots);
    roots.sort();
    roots
}

/// Whether `path` is the module file `root` or a file below its module.
pub fn in_tree(path: &str, root: &str) -> bool {
    path == root || path.starts_with(&format!("{}/", children_dir(root)))
}

/// The lines of a file whose code names `feature = "worker"` (comments and strings do not
/// count).
fn worker_cfg_lines(path: &str, text: &str) -> Vec<Breach> {
    let code = code_view(path, text);
    code.lines()
        .zip(text.lines())
        .enumerate()
        .filter(|(_, (code_line, text_line))| {
            code_line.contains("feature")
                && text_line.replace(' ', "").contains("feature=\"worker\"")
        })
        .map(|(index, (_, text_line))| breach(path, index + 1, REDUNDANT_WORKER_CFG, text_line))
        .collect()
}

/// Every redundant worker cfg of the walked files.
pub fn redundant_worker_cfg_breaches(files: &[SourceFile]) -> Vec<Breach> {
    let roots = worker_only_roots(files);
    let mut out = Vec::new();
    for file in files {
        let is_rust = Path::new(&file.path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
        let inside = is_rust && roots.iter().any(|root| in_tree(&file.path, root));
        if let (true, Some(text)) = (inside, file.text()) {
            out.extend(worker_cfg_lines(&file.path, text));
        }
    }
    out
}

fn tree(files: &[(&str, &str)]) -> Vec<SourceFile> {
    files
        .iter()
        .map(|(path, text)| SourceFile::new((*path).to_owned(), text.as_bytes().to_vec()))
        .collect()
}

#[test]
fn the_rule_reports_its_samples() {
    let lib = "#[cfg(feature = \"worker\")]\npub mod coordinator;\npub mod open;\n";
    let positives = tree(&[
        ("src/lib.rs", lib),
        (
            "src/coordinator/mod.rs",
            "mod inner;\n#[cfg(feature = \"worker\")]\nfn f() {}\n",
        ),
        (
            "src/coordinator/inner.rs",
            "fn g() { if cfg!(feature = \"worker\") {} }\n",
        ),
        (
            "src/coordinator/not.rs",
            "#[cfg(not(feature = \"worker\"))]\nfn h() {}\n",
        ),
    ]);
    let found: Vec<(String, usize)> = redundant_worker_cfg_breaches(&positives)
        .into_iter()
        .map(|b| (b.path, b.line))
        .collect();
    let at = |path: &str, line: usize| (path.to_owned(), line);
    assert_eq!(
        found,
        [
            at("src/coordinator/mod.rs", 2),
            at("src/coordinator/inner.rs", 1),
            at("src/coordinator/not.rs", 1),
        ]
    );
    let nested = tree(&[
        ("src/lib.rs", "mod open;\n"),
        (
            "src/open.rs",
            "#[cfg(all(test, feature = \"worker\"))]\nmod tests;\n",
        ),
        (
            "src/open/tests.rs",
            "#[cfg(feature = \"worker\")]\nfn t() {}\n",
        ),
    ]);
    assert_eq!(redundant_worker_cfg_breaches(&nested).len(), 1);
}

#[test]
fn the_rule_passes_its_samples() {
    let lib = "#[cfg(feature = \"worker\")]\npub mod coordinator;\npub mod open;\n";
    let clean = tree(&[
        ("src/lib.rs", lib),
        ("src/open.rs", "#[cfg(feature = \"worker\")]\nfn h() {}\n"),
        ("src/coordinator/mod.rs", "fn a() {}\n"),
        (
            "src/coordinator/text.rs",
            "// #[cfg(feature = \"worker\")]\nconst S: &str = \"feature = \\\"worker\\\"\";\n#[cfg(feature = \"gpu\")]\nfn b() {}\n",
        ),
    ]);
    let found = redundant_worker_cfg_breaches(&clean);
    assert!(found.is_empty(), "the clean tree reports {found:?}");
    let not_roots = tree(&[
        (
            "src/lib.rs",
            "#[cfg(not(feature = \"worker\"))]\nmod fallback;\n#[cfg(any(test, feature = \"worker\"))]\nmod either;\nmod inline { mod x; }\n",
        ),
        (
            "src/fallback.rs",
            "#[cfg(not(feature = \"worker\"))]\nfn a() {}\n",
        ),
        ("src/either.rs", "#[cfg(feature = \"worker\")]\nfn b() {}\n"),
    ]);
    let roots = worker_only_roots(&not_roots);
    assert!(roots.is_empty(), "worker-only roots found: {roots:?}");
    let found = redundant_worker_cfg_breaches(&not_roots);
    assert!(found.is_empty(), "the tree without roots reports {found:?}");
}

#[test]
fn declarations_and_gates_are_read_as_they_are_written() {
    let text = "#[cfg(feature = \"worker\")]\npub mod a;\n#[cfg(feature = \"worker\")]\n// note\n#[doc(hidden)]\npub(crate) mod b; // why\nmod c;\n    mod d;\n#[cfg(feature = \"worker\")]\nfn f() {}\nmod e;\nmod f { }\n";
    assert_eq!(
        mod_declarations(text),
        [
            ("a".to_owned(), true),
            ("b".to_owned(), true),
            ("c".to_owned(), false),
            ("e".to_owned(), false),
        ]
    );
    assert!(names_worker_only("#[cfg(all(test, feature = \"worker\"))]"));
    for not_only in [
        "#[cfg(not(feature = \"worker\"))]",
        "#[cfg(any(test, feature = \"worker\"))]",
        "#[cfg(feature = \"gui\")]",
        "#[derive(Debug)]",
    ] {
        assert!(!names_worker_only(not_only), "{not_only}");
    }
    assert!(in_tree("src/a/b.rs", "src/a/mod.rs") && in_tree("src/a.rs", "src/a.rs"));
    assert!(in_tree("src/a/b.rs", "src/a.rs") && !in_tree("src/ab.rs", "src/a.rs"));
}

/// The trees of the module doc, as (folder, module) pairs, and ungated neighbors that are not
/// worker-only.
const EXPECTED_ROOTS: &[(&str, &str)] = &[
    ("src", "assets"),
    ("src", "coordinator"),
    ("src", "jobs"),
    ("src", "join"),
    ("src", "png_out"),
    ("src", "render_cmd"),
    ("src", "render_core"),
    ("src", "stream_emit"),
    ("src", "validate"),
    ("src/serve", "live_render"),
    ("src/serve", "analysis"),
    ("src/serve", "pattern_score"),
    ("src/serve", "ri_range"),
    ("src/serve", "stream_hub"),
    ("src/serve", "tilt"),
    ("src/serve", "warmup"),
    ("src/serve", "worker_side"),
    ("src/serve", "zoning"),
    ("src/serve", "tests"),
    ("src/serve/connection", "requests"),
    ("src/serve/connection", "batch"),
    ("src/serve/connection", "watch"),
    ("src/control", "jobs"),
    ("src/control", "renders"),
    ("src/test_support", "compare"),
    ("src/test_support", "scene"),
    ("src/test_support", "server"),
    ("src/test_support", "trace"),
    ("src/test_support", "wire"),
];
const UNGATED: &[(&str, &str)] = &[
    ("src", "serve"),
    ("src", "control"),
    ("src", "cli"),
    ("src", "gui"),
    ("src/serve", "connection"),
    ("src/serve", "accept"),
    ("src/control", "status"),
    ("src/test_support", "temp"),
];

#[test]
fn the_worker_only_trees_follow_the_gating() {
    let files = super::walked();
    let roots = worker_only_roots(&files);
    let is_root = |dir: &str, name: &str| {
        roots.contains(&format!("{dir}/{name}.rs"))
            || roots.contains(&format!("{dir}/{name}/mod.rs"))
    };
    for (dir, name) in EXPECTED_ROOTS {
        assert!(
            is_root(dir, name),
            "{dir}/{name} is no worker-only tree: the gating changed, or the doc list is stale"
        );
    }
    for (dir, name) in UNGATED {
        assert!(!is_root(dir, name), "{dir}/{name} is read as worker-only");
    }
    for inside in [
        "src/coordinator/budget.rs",
        "src/serve/tests/estimator.rs",
        "src/render_core/mod.rs",
    ] {
        assert!(
            roots.iter().any(|root| in_tree(inside, root)),
            "{inside} is not in a worker-only tree"
        );
    }
    for outside in [
        "src/serve/accept.rs",
        "src/control/status.rs",
        "src/serve/connection/mod.rs",
    ] {
        assert!(
            !roots.iter().any(|root| in_tree(outside, root)),
            "{outside} is in a worker-only tree"
        );
    }
}
