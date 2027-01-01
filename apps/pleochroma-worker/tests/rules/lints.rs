//! Two rules about what the tree holds besides source text.
//!
//! - `STRAY_FILE`: no file under the worker tree is a leftover of an edit or a merge: the
//!   extensions `.new`, `.tmp`, `.tmp_head`, `.bak`, `.orig` and `.rej`, or a name that starts
//!   with a drive letter and a colon (a Windows path that ended up as a file name). Under
//!   `src/`, `tests/` and `ui/` any file whose extension is none the crate uses (`rs`, `slint`,
//!   `md`, `toml`) is a stray too, whatever it is called (`store.rs.tmp_never`, `does-not-matter`).
//!   The tables of the evidence audit (`.tsv` under `tests/worker_evidence/`) and its run
//!   records (`.txt` under `tests/worker_evidence/runs/`) are the exceptions.
//! - `LINT_GUARD`: function length is held by clippy's `too_many_lines`, so the guard keeps
//!   that lint on: the workspace lints must not switch it off, the worker must take the
//!   workspace lints and set none of its own, and no `clippy.toml` of the workspace may raise
//!   `too-many-lines-threshold` above clippy's default of 100.

use std::{
    fs,
    path::{Path, PathBuf},
};

use pleochroma_rules::Breach;

use super::{Sample, assert_samples, breach};

/// A leftover file in the worker tree.
pub const STRAY_FILE: &str = "STRAY_FILE";
/// A setting that lets a long function pass.
pub const LINT_GUARD: &str = "LINT_GUARD";
/// The extensions of the leftovers of an edit or a merge.
const STRAY_EXTENSIONS: [&str; 6] = ["new", "tmp", "tmp_head", "bak", "orig", "rej"];

/// The folders whose files must all have an extension of [`TREE_EXTENSIONS`].
const TREE_ROOTS: [&str; 3] = ["src/", "tests/", "ui/"];

/// The extensions of the files under [`TREE_ROOTS`]: Rust, Slint, Markdown and TOML.
const TREE_EXTENSIONS: [&str; 4] = ["rs", "slint", "md", "toml"];

/// The folder of the evidence audit, whose tables are tab-separated files.
const EVIDENCE_ROOT: &str = "tests/worker_evidence/";

/// The folder of the audit's run records, which are saved test output.
const RUN_RECORDS: &str = "tests/worker_evidence/runs/";

/// The highest `too-many-lines-threshold` a `clippy.toml` may set (clippy's default).
const MAX_LINES_THRESHOLD: u64 = 100;

/// The file names clippy reads its configuration from.
const CLIPPY_CONFIG_NAMES: [&str; 2] = ["clippy.toml", ".clippy.toml"];

/// The breach for a file of the worker tree that is a leftover, `None` for any other file.
pub fn stray_breach(path: &str) -> Option<Breach> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    let mut chars = name.chars();
    let drive_path =
        chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':');
    let evidence_file = (extension == "tsv" && path.starts_with(EVIDENCE_ROOT))
        || (extension == "txt" && path.starts_with(RUN_RECORDS));
    let why = if STRAY_EXTENSIONS.contains(&extension) {
        "a leftover of an edit or a merge"
    } else if drive_path {
        "a file named like a drive path"
    } else if TREE_ROOTS.iter().any(|root| path.starts_with(root))
        && !TREE_EXTENSIONS.contains(&extension)
        && !evidence_file
    {
        "a file under src, tests or ui with an extension the crate does not use"
    } else {
        return None;
    };
    Some(breach(path, 1, STRAY_FILE, why))
}

/// Every file below `root` (relative paths with `/`), without `target` and the dot folders.
pub fn tree_paths(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    collect(root, "", &mut out);
    out.sort();
    out
}

fn collect(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()));
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() {
            out.push(rel);
        } else if name != "target" && !name.starts_with('.') {
            collect(&entry.path(), &rel, out);
        }
    }
}

/// The leftover files of the worker tree.
pub fn stray_file_breaches() -> Vec<Breach> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    tree_paths(root)
        .iter()
        .filter_map(|path| stray_breach(path))
        .collect()
}

/// Whether the `[workspace.lints.clippy]` table of a workspace manifest keeps `too_many_lines`
/// on: set to anything but `allow` itself, or left to `pedantic` that is not set to `allow`.
pub fn workspace_lint_breaches(path: &str, text: &str) -> Vec<Breach> {
    let (mut in_table, mut pedantic_on, mut explicit) = (false, false, None);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_table = line == "[workspace.lints.clippy]";
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| in_table) else {
            continue;
        };
        let on = !value.contains("\"allow\"");
        match key.trim() {
            "pedantic" => pedantic_on = on,
            "too_many_lines" => explicit = Some(on),
            _ => {}
        }
    }
    if explicit.unwrap_or(pedantic_on) {
        return Vec::new();
    }
    let why = "the workspace lints do not keep clippy::too_many_lines on";
    vec![breach(path, 1, LINT_GUARD, why)]
}

/// Whether a package manifest takes the workspace lints and sets no clippy lint of its own.
pub fn package_lint_breaches(path: &str, text: &str) -> Vec<Breach> {
    let (mut section, mut inherits, mut own) = (String::new(), false, false);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            line.clone_into(&mut section);
            own |= section == "[lints.clippy]";
        } else if section == "[lints]" && line.replace(' ', "") == "workspace=true" {
            inherits = true;
        } else if !line.starts_with('#') && line.contains("too_many_lines") {
            own = true;
        }
    }
    let why = if !inherits {
        "the package does not take the workspace lints"
    } else if own {
        "the package sets clippy lints of its own"
    } else {
        return Vec::new();
    };
    vec![breach(path, 1, LINT_GUARD, why)]
}

/// A `too-many-lines-threshold` above [`MAX_LINES_THRESHOLD`] in a clippy configuration (a
/// value that is no number counts as too high).
pub fn threshold_breaches(path: &str, text: &str) -> Vec<Breach> {
    let mut out = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "too-many-lines-threshold" {
            continue;
        }
        let digits: String = value
            .trim()
            .chars()
            .filter(|c| *c != '_')
            .take_while(char::is_ascii_digit)
            .collect();
        if digits
            .parse::<u64>()
            .ok()
            .is_none_or(|number| number > MAX_LINES_THRESHOLD)
        {
            out.push(breach(path, index + 1, LINT_GUARD, raw));
        }
    }
    out
}

/// The folders whose `clippy.toml` can reach the worker: the workspace root, `apps/*`,
/// `crates/*` and the worker itself.
fn clippy_config_dirs(workspace: &Path, worker: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![
        workspace.to_path_buf(),
        workspace.join(".cargo"),
        worker.to_path_buf(),
    ];
    for group in ["apps", "crates"] {
        if let Ok(entries) = fs::read_dir(workspace.join(group)) {
            let mut members: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
            members.sort();
            dirs.extend(members.into_iter().filter(|member| member.is_dir()));
        }
    }
    dirs
}

/// The breaches of the `LINT_GUARD` rule in the real manifests and clippy configurations.
pub fn lint_guard_breaches() -> Vec<Breach> {
    let worker = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = worker.join("../..");
    let read = |path: &Path| {
        fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
    };
    let mut out = workspace_lint_breaches("../../Cargo.toml", &read(&workspace.join("Cargo.toml")));
    out.extend(package_lint_breaches(
        "Cargo.toml",
        &read(&worker.join("Cargo.toml")),
    ));
    for dir in clippy_config_dirs(&workspace, worker) {
        for name in CLIPPY_CONFIG_NAMES {
            let file = dir.join(name);
            if file.is_file() {
                let label = file.to_string_lossy().replace('\\', "/");
                out.extend(threshold_breaches(&label, &read(&file)));
            }
        }
    }
    out
}

#[test]
fn stray_rule_reports_its_samples() {
    let rule = |path: &str, _: &str| stray_breach(path).into_iter().collect::<Vec<_>>();
    let positives: &[Sample<'_>] = &[
        ("src/a.rs.new", ""),
        ("src/a.rs.bakery", ""),
        ("src/serve/x.tmp", ""),
        ("src/a.rs.tmp_head", ""),
        ("docs/a.md.bak", ""),
        ("src/a.rs.orig", ""),
        ("Cargo.toml.rej", ""),
        ("C:", ""),
        ("src/C:", ""),
        ("src/C:\\temp\\x.rs", ""),
        ("x.bak", ""),
        ("src/settings/store.rs.tmp_never", ""),
        ("tests/gui_screens/checks.rs.new", ""),
        ("src/serve/connection/batch/tests.rs.tmp_head", ""),
        ("src/does-not-matter", ""),
        ("ui/pages/a.slint.keep", ""),
        ("tests/data.json", ""),
        ("tests/data.tsv", ""),
        ("src/worker_evidence/a.tsv", ""),
        ("tests/worker_evidence/records/a.tsv.bak", ""),
        ("tests/worker_evidence/a.txt", ""),
        ("src/worker_evidence/runs/a.txt", ""),
    ];
    let negatives: &[Sample<'_>] = &[
        ("src/a.rs", ""),
        ("Cargo.toml", ""),
        ("src/new.rs", ""),
        ("src/tmp/a.rs", ""),
        ("docs/backup.md", ""),
        ("docs/a.rs.bakery", ""),
        ("src/CC.rs", ""),
        ("src/settings/store.rs", ""),
        ("tests/gui_screens/checks.rs", ""),
        ("ui/pages/a.slint", ""),
        ("src/serve/README.md", ""),
        ("packaging/openrc/pleochroma-worker", ""),
        ("docs/diagram.svg", ""),
        ("tests/worker_evidence/records/t1_1.tsv", ""),
        ("tests/worker_evidence/runs/1-run.txt", ""),
    ];
    assert_samples("stray rule", rule, positives, negatives);
}

#[test]
fn the_tree_walk_sees_the_worker_and_skips_target() {
    let paths = tree_paths(Path::new(env!("CARGO_MANIFEST_DIR")));
    for expected in [
        "Cargo.toml",
        "src/lib.rs",
        "tests/rules/main.rs",
        "tests/rules/lints.rs",
    ] {
        assert!(
            paths.iter().any(|p| p == expected),
            "the walk misses {expected}"
        );
    }
    assert!(
        paths.iter().all(|p| !p.starts_with("target/")),
        "the walk entered target"
    );
}

#[test]
fn workspace_lint_guard_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        (
            "Cargo.toml",
            "[workspace.lints.clippy]\ntoo_many_lines = { level = \"allow\" }\n",
        ),
        (
            "Cargo.toml",
            "[workspace.lints.clippy]\npedantic = { level = \"allow\", priority = -1 }\n",
        ),
        (
            "Cargo.toml",
            "[workspace.lints.clippy]\npedantic = { level = \"warn\", priority = -1 }\ntoo_many_lines = \"allow\"\n",
        ),
        (
            "Cargo.toml",
            "[workspace.lints.clippy]\nnursery = { level = \"warn\", priority = -1 }\n",
        ),
        ("Cargo.toml", "[package]\nname = \"x\"\n"),
        (
            "Cargo.toml",
            "[workspace.lints.rust]\npedantic = \"warn\"\n",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "Cargo.toml",
            "[workspace.lints.clippy]\npedantic = { level = \"warn\", priority = -1 }\nfloat_cmp = { level = \"allow\" }\n",
        ),
        (
            "Cargo.toml",
            "[workspace.lints.clippy]\npedantic = { level = \"allow\", priority = -1 }\ntoo_many_lines = \"warn\"\n",
        ),
        (
            "Cargo.toml",
            "[workspace.lints.clippy]\ntoo_many_lines = { level = \"deny\" }\n",
        ),
        (
            "Cargo.toml",
            "[workspace.lints.clippy]\npedantic = \"warn\"\n[workspace.lints.rust]\nunsafe_code = \"allow\"\n",
        ),
    ];
    assert_samples(
        "workspace lint guard",
        workspace_lint_breaches,
        positives,
        negatives,
    );
}

#[test]
fn package_lint_guard_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        ("Cargo.toml", "[package]\nname = \"x\"\n"),
        (
            "Cargo.toml",
            "[lints]\nworkspace = true\n[lints.clippy]\npedantic = \"warn\"\n",
        ),
        ("Cargo.toml", "[lints.clippy]\ntoo_many_lines = \"allow\"\n"),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "Cargo.toml",
            "[package]\nname = \"x\"\n\n[lints]\nworkspace = true\n",
        ),
        (
            "Cargo.toml",
            "[lints]\nworkspace=true\n# too_many_lines stays on\n",
        ),
    ];
    assert_samples(
        "package lint guard",
        package_lint_breaches,
        positives,
        negatives,
    );
}

#[test]
fn threshold_guard_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        ("clippy.toml", "too-many-lines-threshold = 250\n"),
        (
            "clippy.toml",
            "msrv = \"1.80\"\ntoo-many-lines-threshold = 101\n",
        ),
        (
            "clippy.toml",
            "too-many-lines-threshold = 1_000 # long ones\n",
        ),
        ("clippy.toml", "too-many-lines-threshold = \"big\"\n"),
    ];
    let negatives: &[Sample<'_>] = &[
        ("clippy.toml", "too-many-lines-threshold = 100\n"),
        ("clippy.toml", "too-many-lines-threshold = 60\n"),
        ("clippy.toml", "# too-many-lines-threshold = 250\n"),
        (
            "clippy.toml",
            "msrv = \"1.80\"\ncognitive-complexity-threshold = 400\n",
        ),
        ("clippy.toml", ""),
    ];
    assert_samples("threshold guard", threshold_breaches, positives, negatives);
}

#[test]
fn the_guard_finds_the_real_workspace_files() {
    let worker = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace = worker.join("../..");
    let text = fs::read_to_string(workspace.join("Cargo.toml")).expect("the workspace manifest");
    assert!(
        text.contains("[workspace.lints.clippy]"),
        "the lint table moved: the guard reads nothing"
    );
    let dirs = clippy_config_dirs(&workspace, worker);
    assert!(
        dirs.len() > 10,
        "the guard looks at only {} folders",
        dirs.len()
    );
}
