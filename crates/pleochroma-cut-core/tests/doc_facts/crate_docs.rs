//! Doc facts of `pleochroma-cut-core`: the crate docs and the manifest
//! against the code they describe.

use super::{Fact, Rel, check};

const LIB: &str = include_str!("../../src/lib.rs");
const MANIFEST: &str = include_str!("../../Cargo.toml");
const PHOTOMETRY: &str = include_str!("../../src/rough_plan/photometry/mod.rs");

/// The module names the crate docs list as `//! - [`name`]: ...` items, sorted.
fn listed_modules() -> Vec<String> {
    let mut names: Vec<String> = LIB
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .filter_map(|line| line.strip_prefix("//! - [`"))
        .filter_map(|rest| rest.split_once("`]"))
        .map(|(name, _)| name.to_owned())
        .collect();
    names.sort();
    names
}

/// The public modules `lib.rs` declares, sorted. A module behind a `#[cfg(...)]` (the test
/// fixtures, which have their own doc comment) is not one of the pieces the crate docs list.
fn declared_modules() -> Vec<String> {
    let lines: Vec<&str> = LIB.lines().collect();
    let mut names: Vec<String> = lines
        .iter()
        .enumerate()
        .filter(|&(at, _)| at == 0 || !lines[at - 1].starts_with("#[cfg("))
        .filter_map(|(_, line)| line.strip_prefix("pub mod "))
        .filter_map(|rest| rest.strip_suffix(';'))
        .map(str::to_owned)
        .collect();
    names.sort();
    names
}

/// The crate docs list every public module, and only those.
#[test]
fn the_crate_docs_list_every_public_module() {
    check(&[Fact {
        row: "lib.rs docs: the pieces are the public modules",
        file: "src/lib.rs",
        stated: listed_modules(),
        rel: Rel::Equal,
        code: declared_modules(),
    }]);
}

/// The manifest comments do not state how many dependencies the crate has (it has more
/// than any such count said).
#[test]
fn the_manifest_states_no_dependency_count() {
    let lower = MANIFEST.to_lowercase();
    for phrase in ["real dependencies only", "two real dependencies"] {
        assert!(!lower.contains(phrase), "Cargo.toml still says: {phrase}");
    }
}

fn manifest() -> toml::Table {
    MANIFEST.parse().expect("the manifest is TOML")
}

fn is_optional(table: &toml::Table, name: &str) -> bool {
    table
        .get(name)
        .and_then(toml::Value::as_table)
        .and_then(|entry| entry.get("optional"))
        .and_then(toml::Value::as_bool)
        == Some(true)
}

/// The photo decoders (`image`, `rawler`) are optional dependencies behind the one
/// feature `photo-decode`, off by default, and the manifest has no feature that gates nothing.
#[test]
fn the_photo_decoders_are_optional_dependencies_behind_one_feature() {
    let manifest = manifest();
    let features = manifest
        .get("features")
        .and_then(toml::Value::as_table)
        .expect("the manifest has features");
    let mut names: Vec<&str> = features.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["default", "photo-decode", "test-fixtures"]);
    let list = |name: &str| -> Vec<String> {
        features[name]
            .as_array()
            .expect("a feature is a list")
            .iter()
            .map(|entry| entry.as_str().expect("a feature entry is text").to_owned())
            .collect()
    };
    assert!(list("default").is_empty(), "no feature is on by default");
    assert_eq!(list("photo-decode"), ["dep:image", "dep:rawler"]);

    let dependencies = manifest["dependencies"].as_table().expect("dependencies");
    assert!(is_optional(dependencies, "image"), "image is optional");
    assert!(
        !dependencies.contains_key("rawler"),
        "rawler is not built on every target"
    );
    let off_wasm = manifest["target"]["cfg(not(target_arch = \"wasm32\"))"]["dependencies"]
        .as_table()
        .expect("the non-wasm dependencies");
    assert!(is_optional(off_wasm, "rawler"), "rawler is optional");
}

/// The photo decode modules exist only with the feature, so a build without it holds no
/// code that calls `image` or `rawler`.
#[test]
fn the_photo_decode_modules_are_declared_under_the_feature() {
    let lines: Vec<&str> = PHOTOMETRY.lines().collect();
    for module in ["mod decode;", "mod raw;"] {
        let at = lines
            .iter()
            .position(|line| *line == module)
            .unwrap_or_else(|| panic!("photometry/mod.rs declares `{module}`"));
        assert!(
            at > 0 && lines[at - 1].contains("feature = \"photo-decode\""),
            "`{module}` is not under the photo-decode feature"
        );
    }
}
