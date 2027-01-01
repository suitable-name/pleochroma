//! The libtest paths of a crate's `#[test]` functions, read from its module tree, and the
//! `cargo test` filters of a run script checked against them.
//!
//! libtest matches a filter as a substring of a test's full path (module path and function
//! name, without the crate name). A filter that is a substring of no path runs zero tests and the
//! step passes. The paths come from following the `mod` declarations from the crate root, so a
//! test that moved to another module, and a file that no `mod` declares, are seen as they are.

mod lexer;

#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use crate::script_filters::{cargo_test_commands, filters_of, package_of};
use lexer::{Tok, tokenize};

/// The target of a `cargo test` step: `--lib` is [`TestTarget::Lib`], `--test NAME` is
/// [`TestTarget::Test`] with the name, and a command with neither is [`TestTarget::Any`], every
/// target of the package.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TestTarget {
    /// The library (or, without one, the binary) target.
    Lib,
    /// The integration test `tests/NAME.rs` or `tests/NAME/main.rs`.
    Test(String),
    /// Every target of the package.
    Any,
}

impl TestTarget {
    fn of_command(command: &str) -> Self {
        let mut tokens = command.split_whitespace();
        while let Some(token) = tokens.next() {
            match token {
                "--lib" => return Self::Lib,
                "--test" => {
                    if let Some(name) = tokens.next() {
                        return Self::Test(name.to_owned());
                    }
                }
                _ => {}
            }
        }
        Self::Any
    }

    /// Whether the crate at `crate_dir` has this target.
    fn exists_in(&self, crate_dir: &Path) -> bool {
        match self {
            Self::Lib => crate_dir.join("src/lib.rs").is_file(),
            Self::Test(name) => {
                let tests = crate_dir.join("tests");
                tests.join(format!("{name}.rs")).is_file()
                    || tests.join(name).join("main.rs").is_file()
            }
            Self::Any => true,
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::Lib => "--lib".to_owned(),
            Self::Test(name) => format!("--test {name}"),
            Self::Any => "no target flag".to_owned(),
        }
    }
}

/// The target and the filters of every `cargo test` command of `script` whose `-p` is exactly
/// `package`.
#[must_use]
pub fn cargo_test_steps(script: &str, package: &str) -> Vec<(TestTarget, Vec<String>)> {
    cargo_test_commands(script)
        .iter()
        .filter(|command| package_of(command) == Some(package))
        .map(|command| (TestTarget::of_command(command), filters_of(command)))
        .collect()
}

/// What the walk knows of the `#[test]` fns of a target, each set by full libtest path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestInventory {
    /// Every test.
    pub all: BTreeSet<String>,
    /// Pinned to x86_64 Linux: an ignore reason names it, or the body reads a platform gate.
    pub pinned: BTreeSet<String>,
    /// Ignored on every platform.
    pub ignored: BTreeSet<String>,
    /// Ignored because they write files.
    pub writers: BTreeSet<String>,
}

/// The names a test body reads to compare its pinned values on the pinned platform only.
const PLATFORM_GATES: [&str; 2] = ["PINNED_PLATFORM", "assert_golden"];

/// The attributes seen since the last item.
#[derive(Default)]
struct Pending {
    test: bool,
    path: Option<String>,
    /// An `#[ignore]` that holds on every platform.
    ignored: bool,
    /// The reason of an `ignore = ".."`, also inside a `cfg_attr`.
    reason: Option<String>,
}

/// The reason of the `ignore = ".."` in an attribute body.
fn ignore_reason(body: &[Tok]) -> Option<String> {
    body.windows(3).find_map(|window| match window {
        [Tok::Ident(name), Tok::Punct('='), Tok::Str(reason)] if name == "ignore" => {
            Some(reason.clone())
        }
        _ => None,
    })
}

/// Records the test `path` whose attributes are `pending`.
fn record_test(out: &mut TestInventory, path: &str, pending: &Pending) {
    out.all.insert(path.to_owned());
    if pending.ignored {
        out.ignored.insert(path.to_owned());
    }
    if let Some(reason) = &pending.reason {
        if reason.contains("x86_64 Linux") {
            out.pinned.insert(path.to_owned());
        }
        if reason.starts_with("writes") {
            out.writers.insert(path.to_owned());
        }
    }
}

/// Reads the attribute that starts at `toks[from]` (a `#`) into `pending` and returns the index
/// after it. Inner attributes (`#![..]`) mark nothing.
fn read_attr(toks: &[Tok], from: usize, pending: &mut Pending) -> usize {
    let mut i = from + 1;
    let inner = toks.get(i) == Some(&Tok::Punct('!'));
    if inner {
        i += 1;
    }
    if toks.get(i) != Some(&Tok::Punct('[')) {
        return from + 1;
    }
    let start = i + 1;
    let mut level = 0usize;
    while i < toks.len() {
        match toks[i] {
            Tok::Punct('[') => level += 1,
            Tok::Punct(']') => {
                level -= 1;
                if level == 0 {
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let body = &toks[start..i.min(toks.len())];
    if !inner {
        match body {
            [Tok::Ident(name)] if name == "test" => pending.test = true,
            [Tok::Ident(name), Tok::Punct('='), Tok::Str(file)] if name == "path" => {
                pending.path = Some(file.clone());
            }
            _ => {}
        }
        if matches!(body.first(), Some(Tok::Ident(name)) if name == "ignore") {
            pending.ignored = true;
        }
        if let Some(reason) = ignore_reason(body) {
            pending.reason = Some(reason);
        }
    }
    i + 1
}

/// An inline `mod name { .. }` that is open: the brace depth outside it.
struct Scope {
    name: String,
    depth: usize,
}

/// Walks the file of module `prefix`; `child_dir` is the folder that holds the files of its
/// `mod x;` children.
///
/// # Panics
///
/// When the file or a declared child file cannot be read.
fn scan_file(file: &Path, child_dir: &Path, prefix: &[String], out: &mut TestInventory) {
    let text =
        fs::read_to_string(file).unwrap_or_else(|e| panic!("reading {}: {e}", file.display()));
    let toks = tokenize(&text);
    let mut scopes: Vec<Scope> = Vec::new();
    let mut depth = 0usize;
    let mut pending = Pending::default();
    // The test fn whose body is open, with the brace depth outside it.
    let mut open: Option<(String, usize)> = None;
    let mut i = 0;
    while i < toks.len() {
        let mut step = 1;
        match &toks[i] {
            Tok::Punct('#') => {
                i = read_attr(&toks, i, &mut pending);
                continue;
            }
            Tok::Punct('{') => {
                depth += 1;
                pending = Pending::default();
            }
            Tok::Punct('}') => {
                depth = depth.saturating_sub(1);
                if scopes.last().is_some_and(|scope| scope.depth == depth) {
                    scopes.pop();
                }
                if open.as_ref().is_some_and(|(_, outside)| *outside == depth) {
                    open = None;
                }
                pending = Pending::default();
            }
            Tok::Punct(';') => pending = Pending::default(),
            Tok::Ident(word) if word == "fn" => {
                if let (Some(Tok::Ident(name)), true) = (toks.get(i + 1), pending.test) {
                    let path = join(&module_path(prefix, &scopes), name);
                    record_test(out, &path, &pending);
                    open = Some((path, depth));
                }
                pending = Pending::default();
            }
            Tok::Ident(word) if word == "mod" => {
                if let (Some(Tok::Ident(name)), Some(after)) = (toks.get(i + 1), toks.get(i + 2)) {
                    match after {
                        Tok::Punct('{') => {
                            scopes.push(Scope {
                                name: name.clone(),
                                depth,
                            });
                            depth += 1;
                            step = 3;
                        }
                        Tok::Punct(';') => {
                            let mut base = child_dir.to_path_buf();
                            base.extend(scopes.iter().map(|scope| &scope.name));
                            let module = module_path(prefix, &scopes);
                            descend(file, &base, &module, name, pending.path.as_deref(), out);
                            step = 3;
                        }
                        _ => {}
                    }
                }
                pending = Pending::default();
            }
            Tok::Ident(word) if PLATFORM_GATES.contains(&word.as_str()) => {
                if let Some((path, _)) = &open {
                    out.pinned.insert(path.clone());
                }
            }
            _ => {}
        }
        i += step;
    }
}

/// The module path at a point of a file: the file's own module and the inline modules open
/// there.
fn module_path(prefix: &[String], scopes: &[Scope]) -> Vec<String> {
    prefix
        .iter()
        .cloned()
        .chain(scopes.iter().map(|scope| scope.name.clone()))
        .collect()
}

/// `module` and `name` joined with `::`.
fn join(module: &[String], name: &str) -> String {
    module
        .iter()
        .map(String::as_str)
        .chain([name])
        .collect::<Vec<_>>()
        .join("::")
}

/// Follows `mod name;` declared in `declaring`, whose children live in `base`.
///
/// # Panics
///
/// When the module's file does not exist.
fn descend(
    declaring: &Path,
    base: &Path,
    module: &[String],
    name: &str,
    path_attr: Option<&str>,
    out: &mut TestInventory,
) {
    let declaring_dir = declaring.parent().unwrap_or_else(|| Path::new("."));
    let (file, child_dir) = path_attr.map_or_else(
        || {
            let flat = base.join(format!("{name}.rs"));
            let nested = base.join(name).join("mod.rs");
            let file = if flat.is_file() { flat } else { nested };
            (file, base.join(name))
        },
        |relative| {
            let file = declaring_dir.join(relative);
            let dir = file.parent().unwrap_or(declaring_dir).to_path_buf();
            (file, dir)
        },
    );
    assert!(
        file.is_file(),
        "`mod {name};` in {} has no file {}{}",
        declaring.display(),
        file.display(),
        if path_attr.is_some() {
            String::new()
        } else {
            format!(" (nor {}.rs)", base.join(name).display())
        }
    );
    let mut child = module.to_vec();
    child.push(name.to_owned());
    scan_file(&file, &child_dir, &child, out);
}

/// Walks a crate root file: its children live in the file's own folder.
fn scan_root(file: &Path, out: &mut TestInventory) {
    let dir = file.parent().unwrap_or_else(|| Path::new("."));
    scan_file(file, dir, &[], out);
}

/// The crate roots of a target folder: every `NAME.rs` and every `NAME/main.rs` in `dir`.
fn roots_below(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut roots = Vec::new();
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("listing {}: {e}", dir.display()))
            .path();
        if path.is_dir() {
            let main = path.join("main.rs");
            if main.is_file() {
                roots.push(main);
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            roots.push(path);
        }
    }
    roots
}

/// The full libtest path of every `#[test]` fn that `target` of the crate at `crate_dir`
/// compiles.
///
/// [`TestTarget::Lib`] walks from `src/lib.rs` (else `src/main.rs`),
/// [`TestTarget::Test`] from `tests/NAME.rs` or `tests/NAME/main.rs`, [`TestTarget::Any`] from
/// the library, the binary and every integration test.
///
/// # Panics
///
/// When the target has no root file, a `mod x;` has no file, or a file cannot be read.
#[must_use]
pub fn test_paths(crate_dir: &Path, target: &TestTarget) -> BTreeSet<String> {
    test_inventory(crate_dir, target).all
}

/// The [`TestInventory`] of `target` of the crate at `crate_dir`; the roots are those of
/// [`test_paths`].
///
/// # Panics
///
/// As [`test_paths`].
#[must_use]
pub fn test_inventory(crate_dir: &Path, target: &TestTarget) -> TestInventory {
    let mut out = TestInventory::default();
    let src = crate_dir.join("src");
    match target {
        TestTarget::Lib => {
            let root = [src.join("lib.rs"), src.join("main.rs")]
                .into_iter()
                .find(|file| file.is_file())
                .unwrap_or_else(|| panic!("{} has no lib.rs or main.rs", src.display()));
            scan_root(&root, &mut out);
        }
        TestTarget::Test(name) => {
            let tests = crate_dir.join("tests");
            let root = [
                tests.join(format!("{name}.rs")),
                tests.join(name).join("main.rs"),
            ]
            .into_iter()
            .find(|file| file.is_file())
            .unwrap_or_else(|| {
                panic!(
                    "no tests/{name}.rs or tests/{name}/main.rs in {}",
                    crate_dir.display()
                )
            });
            scan_root(&root, &mut out);
        }
        TestTarget::Any => {
            for root in [src.join("lib.rs"), src.join("main.rs")] {
                if root.is_file() {
                    scan_root(&root, &mut out);
                }
            }
            for root in roots_below(&crate_dir.join("tests")) {
                scan_root(&root, &mut out);
            }
        }
    }
    out
}

/// The bare names of the `#[test]` fns that any target of the crate at `crate_dir` compiles.
///
/// The roots are `src/lib.rs`, `src/main.rs`, a `lib.rs` at the top of the folder, and the
/// targets in `src/bin`, `tests`, `examples` and `benches`.
///
/// # Panics
///
/// As [`test_paths`].
#[must_use]
pub fn test_names(crate_dir: &Path) -> BTreeSet<String> {
    let mut out = TestInventory::default();
    let folders = ["src/bin", "tests", "examples", "benches"];
    let roots = ["src/lib.rs", "src/main.rs", "lib.rs"]
        .into_iter()
        .map(|file| crate_dir.join(file))
        .filter(|file| file.is_file())
        .chain(
            folders
                .into_iter()
                .flat_map(|folder| roots_below(&crate_dir.join(folder))),
        );
    for root in roots {
        scan_root(&root, &mut out);
    }
    out.all
        .iter()
        .map(|path| {
            path.rsplit_once("::")
                .map_or(path.as_str(), |(_, name)| name)
                .to_owned()
        })
        .collect()
}

/// The filters that are a substring of no path of `paths`, one message line each.
#[must_use]
pub fn filters_without_tests(filters: &[String], paths: &BTreeSet<String>) -> Vec<String> {
    filters
        .iter()
        .filter(|filter| !paths.iter().any(|path| path.contains(filter.as_str())))
        .map(|filter| format!("`{filter}` is a substring of no test path"))
        .collect()
}

/// How many filters the `cargo test -p package` lines of `script` have, and the dead ones.
///
/// A filter is dead when it matches no test of its step's target in the crate at `crate_dir`;
/// each message names the target. The paths of a target are computed once.
///
/// # Panics
///
/// As [`test_paths`].
#[must_use]
pub fn dead_script_filters(script: &str, package: &str, crate_dir: &Path) -> (usize, Vec<String>) {
    let mut cache: BTreeMap<TestTarget, BTreeSet<String>> = BTreeMap::new();
    let mut checked = 0;
    let mut dead = Vec::new();
    for (target, filters) in cargo_test_steps(script, package) {
        checked += filters.len();
        let paths = cache
            .entry(target.clone())
            .or_insert_with_key(|key| test_paths(crate_dir, key));
        for line in filters_without_tests(&filters, paths) {
            dead.push(format!("[{}] {line}", target.describe()));
        }
    }
    (checked, dead)
}

/// The pinned tests of the crate that no step of `script` for `package` runs.
///
/// A test is not run when no filter of a step of its target matches it, or when it is ignored
/// on every platform and the step does not include ignored tests.
///
/// # Panics
///
/// As [`test_paths`].
#[must_use]
pub fn unreached_pins(script: &str, package: &str, crate_dir: &Path) -> Vec<String> {
    let mut left = test_inventory(crate_dir, &TestTarget::Any).pinned;
    for command in cargo_test_commands(script) {
        if left.is_empty() || package_of(&command) != Some(package) {
            continue;
        }
        let inventory = test_inventory(crate_dir, &TestTarget::of_command(&command));
        let filters = filters_of(&command);
        let include = command.contains(" --include-ignored");
        let only = command.contains(" --ignored ");
        for path in inventory.pinned {
            let ignored = inventory.ignored.contains(&path);
            let selected = include || ignored == only;
            let matched = filters.is_empty() || filters.iter().any(|f| path.contains(f.as_str()));
            if selected && matched {
                left.remove(&path);
            }
        }
    }
    left.into_iter().collect()
}

/// The ignored tests of the crate that a step of `script` runs although it must not.
///
/// The script runs one build of the whole workspace, so a filter reaches every crate that has
/// the step's target. In the step's own `package` an `--include-ignored` step must run no test
/// that writes a golden or reference file; in every other crate a step that runs ignored tests
/// must match none at all, neither a writer nor a slow one.
///
/// # Panics
///
/// As [`test_paths`].
#[must_use]
pub fn unwanted_ignored(script: &str, package: &str, crate_dir: &Path) -> Vec<String> {
    let mut found = BTreeSet::new();
    for command in cargo_test_commands(script) {
        let include = command.contains(" --include-ignored");
        let target = TestTarget::of_command(&command);
        if !(include || command.contains(" --ignored ")) || !target.exists_in(crate_dir) {
            continue;
        }
        let inventory = test_inventory(crate_dir, &target);
        let banned = if package_of(&command) != Some(package) {
            inventory.ignored
        } else if include {
            inventory.writers
        } else {
            continue;
        };
        let filters = filters_of(&command);
        found.extend(banned.into_iter().filter(|path| {
            filters.is_empty() || filters.iter().any(|f| path.contains(f.as_str()))
        }));
    }
    found.into_iter().collect()
}
