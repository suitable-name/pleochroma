//! Tests of the test-path walk, on a scratch crate.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use super::{
    TestTarget, cargo_test_steps, dead_script_filters, filters_without_tests, test_inventory,
    test_paths, unreached_pins, unwanted_ignored,
};

const LIB: &str = "mod a;\n\
#[path = \"other_place.rs\"]\n\
mod p;\n\
#[cfg(test)]\n\
mod tests {\n\
    #[test]\n\
    fn root_test() {}\n\
}\n";

const A: &str = "mod b;\n\
fn keep<'a>(x: &'a str) -> &'a str { x }\n\
fn brace() -> char { '{' }\n\
fn quote() -> char { '\\'' }\n\
#[cfg(test)]\n\
mod inner {\n\
    #[test]\n\
    #[ignore = \"a { brace\"]\n\
    fn u() {}\n\
}\n";

const B: &str = "#[test]\n\
fn v() {}\n\
const S: &str = \"mod fake { #[test] fn w() {} }\";\n\
const R: &str = r#\"}\"#;\n\
// #[test] fn x() {}\n\
/* outer /* nested */ #[test] fn y() {} */\n";

fn write(root: &Path, relative: &str, text: &str) {
    let file = root.join(relative);
    fs::create_dir_all(file.parent().expect("a parent folder")).expect("a scratch folder");
    fs::write(&file, text).expect("a scratch file");
}

fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("{name}_{}", std::process::id()));
    fs::remove_dir_all(&root).ok();
    write(&root, "src/lib.rs", LIB);
    write(&root, "src/a.rs", A);
    write(&root, "src/a/b.rs", B);
    write(&root, "src/other_place.rs", "#[test]\nfn q() {}\n");
    write(&root, "src/stale.rs", "#[test]\nfn s() {}\n");
    write(&root, "tests/it.rs", "#[test]\nfn i() {}\n");
    write(&root, "tests/dir/main.rs", "mod sub;\n");
    write(&root, "tests/dir/sub.rs", "#[test]\nfn j() {}\n");
    root
}

fn set(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}

/// WIN-PINS: the walk follows the `mod` declarations and ignores stale files. Lib, integration file
/// and integration folder targets yield exactly the tests the compiler sees: inline modules,
/// `#[path]` modules, lifetimes, char literals, strings, raw strings and comments do not
/// confuse the walk, and an undeclared file contributes nothing.
#[test]
fn the_walk_follows_mod_declarations_and_ignores_stale_files() {
    let root = scratch("test_paths_walk");
    let lib = test_paths(&root, &TestTarget::Lib);
    let it = test_paths(&root, &TestTarget::Test("it".to_owned()));
    let dir = test_paths(&root, &TestTarget::Test("dir".to_owned()));
    let any = test_paths(&root, &TestTarget::Any);
    fs::remove_dir_all(&root).ok();
    assert_eq!(
        lib,
        set(&["tests::root_test", "a::inner::u", "a::b::v", "p::q"])
    );
    assert_eq!(it, set(&["i"]));
    assert_eq!(dir, set(&["sub::j"]));
    assert_eq!(
        any,
        set(&[
            "tests::root_test",
            "a::inner::u",
            "a::b::v",
            "p::q",
            "i",
            "sub::j"
        ])
    );
}

/// WIN-PINS: a filter must be a substring of a full test path. A filter whose test moved to
/// another module, a filter for an undeclared file and a filter for text in a string are dead.
#[test]
fn a_filter_must_be_a_substring_of_a_full_test_path() {
    let root = scratch("test_paths_filters");
    let lib = test_paths(&root, &TestTarget::Lib);
    fs::remove_dir_all(&root).ok();
    let live = ["a::b::v", "a::b", "inner::u"].map(str::to_owned);
    assert_eq!(filters_without_tests(&live, &lib), Vec::<String>::new());
    let dead = ["a::v", "stale::s", "fake"].map(str::to_owned);
    assert_eq!(filters_without_tests(&dead, &lib).len(), 3);
}

/// WIN-PINS: a `mod x;` without its file panics instead of passing as a crate without tests.
#[test]
#[should_panic(expected = "has no file")]
fn a_mod_without_a_file_panics_naming_both() {
    let root = scratch("test_paths_missing");
    write(&root, "src/lib.rs", "mod gone;\n");
    let result = std::panic::catch_unwind(|| test_paths(&root, &TestTarget::Lib));
    fs::remove_dir_all(&root).ok();
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

fn script() -> String {
    [
        "pin_step a cpu pk lib a::b",
        "pin_step b cpu pk test:it c::d",
        "pin_step c cpu pk lib e::f",
        "pin_step d cpu other lib g",
    ]
    .join("\r\n")
}

/// WIN-PINS: each step keeps its own target (`lib` or `test:NAME`) and filters.
#[test]
fn each_step_keeps_its_own_target_and_filters() {
    let steps = cargo_test_steps(&script(), "pk");
    assert_eq!(
        steps,
        [
            (TestTarget::Lib, vec!["a::b".to_owned()]),
            (TestTarget::Test("it".to_owned()), vec!["c::d".to_owned()]),
            (TestTarget::Lib, vec!["e::f".to_owned()]),
        ]
    );
}

const PINS: &str = "#[test]\n\
#[cfg_attr(not(x), ignore = \"pinned on x86_64 Linux with glibc\")]\n\
fn by_reason() {}\n\
#[test]\n\
fn by_gate() { if PINNED_PLATFORM { check(); } }\n\
#[test]\n\
#[ignore = \"over 60 s\"]\n\
fn slow() { assert_golden(true, \"\"); }\n\
#[test]\n\
#[ignore = \"writes the files\"]\n\
fn writer() {}\n\
#[test]\n\
fn plain() {}\n\
fn helper() { let _ = PINNED_PLATFORM; }\n";

/// A test is pinned by its ignore reason or by a platform gate in its body; the gate of a
/// helper pins nothing, and the ignored and writing tests are told apart.
#[test]
fn the_inventory_tells_pinned_ignored_and_writing_tests() {
    let root = scratch("test_paths_pins");
    write(&root, "src/lib.rs", PINS);
    let inventory = test_inventory(&root, &TestTarget::Lib);
    let script = [
        "pin_step a cpu pk lib by_reason slow",
        "pin_step b cpu pk lib writer --include-ignored",
    ]
    .join("\n");
    let unreached = unreached_pins(&script, "pk", &root);
    let own = unwanted_ignored(&script, "pk", &root);
    // The same crate seen from a step of another package: every ignored test counts.
    let others = "pin_step c cpu elsewhere lib slow writer --include-ignored";
    let foreign = unwanted_ignored(others, "pk", &root);
    let missing = unwanted_ignored(
        "pin_step d cpu elsewhere test:absent slow --include-ignored",
        "pk",
        &root,
    );
    fs::remove_dir_all(&root).ok();
    assert_eq!(inventory.pinned, set(&["by_reason", "by_gate", "slow"]));
    assert_eq!(inventory.ignored, set(&["slow", "writer"]));
    assert_eq!(inventory.writers, set(&["writer"]));
    assert_eq!(unreached, ["by_gate", "slow"]);
    assert_eq!(own, ["writer"]);
    assert_eq!(foreign, ["slow", "writer"]);
    assert!(missing.is_empty(), "{missing:?}");
}

/// WIN-PINS: a filter is checked against the target of its own step. `sub::j` lives only in the
/// `dir` integration test, so it is dead under `--lib`.
#[test]
fn a_filter_is_checked_against_the_target_of_its_own_step() {
    let root = scratch("test_paths_steps");
    let text = [
        "pin_step a cpu pk lib a::b::v sub::j",
        "pin_step b cpu pk test:dir sub::j",
    ]
    .join("\n");
    let (checked, dead) = dead_script_filters(&text, "pk", &root);
    fs::remove_dir_all(&root).ok();
    assert_eq!(checked, 3);
    assert_eq!(dead.len(), 1, "{dead:?}");
    assert!(dead[0].starts_with("[--lib] `sub::j`"), "{dead:?}");
}
