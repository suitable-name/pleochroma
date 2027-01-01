//! DEP-01: the standalone AI and Trainer lockfiles must resolve the same numerical graph.
//!
//! Mirrors `scripts/verify_standalone.py drift` inside `cargo test`: over the patterns in
//! `numerical-lock-packages.txt`, the shared numerical packages must agree on version,
//! checksum and numerical dependency edges. The only recorded difference is the intentional
//! GUI-only optional edge (`ahash` uses `serde` when the Trainer GUI enables it); `ahash` itself
//! is byte-identical in both locks.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

const PATTERNS: &str = include_str!("../numerical-lock-packages.txt");

/// Optional numerical edges that exist only because the Trainer GUI enables a feature.
const GUI_ONLY_OPTIONAL_EDGES: &[(&str, &str)] = &[("ahash", "serde")];

type PackageKey = (String, String, Option<String>);

#[derive(Debug, PartialEq, Eq)]
struct NumericalEntry {
    checksum: Option<String>,
    edges: Vec<(String, String)>,
}

#[derive(Debug, Default)]
struct LockPackage {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    dependencies: Vec<String>,
}

fn quoted_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.strip_prefix(key)?.strip_prefix('"')?.strip_suffix('"')
}

/// Every double-quoted string in `line`, in order.
fn quoted_strings(line: &str) -> Vec<String> {
    let mut strings = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else {
            break;
        };
        strings.push(after[..end].to_owned());
        rest = &after[end + 1..];
    }
    strings
}

/// The `[[package]]` entries of a `Cargo.lock`, scanned line by line like `build.rs`.
fn parse_lock(lock: &str) -> Vec<LockPackage> {
    let mut packages = Vec::new();
    let mut current: Option<LockPackage> = None;
    let mut in_dependencies = false;
    for line in lock.lines() {
        let trimmed = line.trim();
        if trimmed == "[[package]]" {
            if let Some(package) = current.take() {
                packages.push(package);
            }
            current = Some(LockPackage::default());
            in_dependencies = false;
            continue;
        }
        let Some(package) = current.as_mut() else {
            continue;
        };
        if in_dependencies {
            package.dependencies.extend(quoted_strings(trimmed));
            if trimmed.contains(']') {
                in_dependencies = false;
            }
        } else if let Some(rest) = trimmed.strip_prefix("dependencies = [") {
            package.dependencies.extend(quoted_strings(rest));
            if !rest.contains(']') {
                in_dependencies = true;
            }
        } else if let Some(value) = quoted_value(trimmed, "name = ") {
            package.name = value.to_owned();
        } else if let Some(value) = quoted_value(trimmed, "version = ") {
            package.version = value.to_owned();
        } else if let Some(value) = quoted_value(trimmed, "source = ") {
            package.source = Some(value.to_owned());
        } else if let Some(value) = quoted_value(trimmed, "checksum = ") {
            package.checksum = Some(value.to_owned());
        }
    }
    if let Some(package) = current {
        packages.push(package);
    }
    packages
}

fn is_numerical(name: &str) -> bool {
    PATTERNS.lines().any(|pattern| {
        pattern
            .strip_suffix('*')
            .map_or_else(|| name == pattern, |prefix| name.starts_with(prefix))
    })
}

/// Numerical packages keyed by `(name, version, source)` with checksum and resolved numerical
/// dependency edges, as `verify_standalone.py` computes them.
fn numerical_graph(lock: &str) -> BTreeMap<PackageKey, NumericalEntry> {
    let packages = parse_lock(lock);
    let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in &packages {
        by_name
            .entry(package.name.clone())
            .or_default()
            .push(package.version.clone());
    }
    let mut graph = BTreeMap::new();
    for package in &packages {
        if !is_numerical(&package.name) {
            continue;
        }
        let mut edges = Vec::new();
        for dependency in &package.dependencies {
            let (dep_name, qualified) = match dependency.split_once(' ') {
                Some((name, version)) => (name, Some(version)),
                None => (dependency.as_str(), None),
            };
            if !is_numerical(dep_name) {
                continue;
            }
            let dep_version = qualified.map_or_else(
                || {
                    let versions: &[String] = by_name.get(dep_name).map_or(&[], Vec::as_slice);
                    assert_eq!(
                        versions.len(),
                        1,
                        "unqualified dependency {dep_name} of {} has {versions:?}",
                        package.name
                    );
                    versions[0].clone()
                },
                String::from,
            );
            edges.push((dep_name.to_owned(), dep_version));
        }
        edges.sort();
        graph.insert(
            (
                package.name.clone(),
                package.version.clone(),
                package.source.clone(),
            ),
            NumericalEntry {
                checksum: package.checksum.clone(),
                edges,
            },
        );
    }
    graph
}

fn filtered_edges<'a>(name: &str, edges: &'a [(String, String)]) -> Vec<(&'a str, &'a str)> {
    edges
        .iter()
        .filter(|entry| {
            !GUI_ONLY_OPTIONAL_EDGES
                .iter()
                .any(|&(package, optional)| package == name && optional == entry.0.as_str())
        })
        .map(|(dependency, version)| (dependency.as_str(), version.as_str()))
        .collect()
}

fn drift_differences(
    ai: &BTreeMap<PackageKey, NumericalEntry>,
    trainer: &BTreeMap<PackageKey, NumericalEntry>,
) -> Vec<String> {
    let keys: BTreeSet<&PackageKey> = ai.keys().chain(trainer.keys()).collect();
    let mut differences = Vec::new();
    for key in keys {
        let (name, version, _) = key;
        let same = match (ai.get(key), trainer.get(key)) {
            (Some(left), Some(right)) => {
                left.checksum == right.checksum
                    && filtered_edges(name, &left.edges) == filtered_edges(name, &right.edges)
            }
            _ => false,
        };
        if same {
            continue;
        }
        let detail = match (ai.contains_key(key), trainer.contains_key(key)) {
            (false, true) => "missing from AI",
            (true, false) => "missing from Trainer",
            _ => "checksum or numerical dependency edges differ",
        };
        differences.push(format!("{name} {version}: {detail}"));
    }
    differences
}

fn lock_paths() -> (String, String) {
    let trainer = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ai = fs::read_to_string(trainer.join("../../crates/pleochroma-ai/Cargo.lock"))
        .expect("read AI Cargo.lock");
    let trainer_lock =
        fs::read_to_string(trainer.join("Cargo.lock")).expect("read Trainer Cargo.lock");
    (ai, trainer_lock)
}

/// DEP-01: both standalone lockfiles resolve the same numerical packages: same versions, same
/// checksums and the same numerical dependency edges, except the recorded GUI-only optional edge.
#[test]
fn ai_and_trainer_lockfiles_agree_on_the_numerical_graph() {
    let (ai_lock, trainer_lock) = lock_paths();
    let ai = numerical_graph(&ai_lock);
    let trainer = numerical_graph(&trainer_lock);
    let differences = drift_differences(&ai, &trainer);
    let report = differences.join("\n");
    assert!(
        differences.is_empty(),
        "AI and Trainer numerical graphs differ:\n{report}"
    );
    for (name, version) in [
        ("burn", "0.22.1"),
        ("cubecl", "0.11.4"),
        ("wgpu", "30.0.2"),
        ("naga", "30.0.2"),
    ] {
        assert!(
            ai.keys().any(|key| key.0 == name && key.1 == version),
            "{name} {version} missing from the aligned numerical graph"
        );
    }
    let parsed = trainer.len();
    assert!(
        parsed > 20,
        "expected the shared numerical graph to be parsed, got {parsed} packages"
    );
}

/// DEP-01: the drift comparison rejects a deliberate backend version mismatch in the AI lock.
#[test]
fn deliberate_backend_version_mismatch_fails_the_drift_check() {
    let (ai_lock, trainer_lock) = lock_paths();
    let trainer = numerical_graph(&trainer_lock);
    let mut ai = numerical_graph(&ai_lock);
    let key = ai
        .keys()
        .find(|key| key.0 == "wgpu" && key.1 == "30.0.2")
        .cloned()
        .expect("wgpu 30.0.2 in the AI lock");
    let entry = ai.remove(&key).expect("wgpu entry");
    ai.insert((key.0, "30.0.1".to_owned(), key.2), entry);
    let differences = drift_differences(&ai, &trainer);
    assert!(
        differences.iter().any(|row| row.starts_with("wgpu ")),
        "a deliberate WGPU mismatch must be reported: {differences:?}"
    );
}
