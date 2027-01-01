//! The source-text rules that do not read `HELD_TO_THE_TEXT_RULES`.

use std::path::Path;

/// The fixtures `fixture`, `native_text` and `version_lines` live once, in
/// `src/test_support.rs`; the finish and frosting tests use them and keep no copy, and the two
/// Pentalume texts of `cut_meets` carry two names.
#[test]
fn the_test_fixtures_are_not_copied() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(base.join(file)).expect("the file is UTF-8");
    let common = read("src/test_support.rs");
    for name in ["fn fixture(", "fn native_text(", "fn version_lines("] {
        assert!(common.contains(name), "src/test_support.rs lacks {name}");
        for user in ["tests/frosting.rs", "tests/surface/main.rs"] {
            assert!(
                !read(user).contains(name),
                "{user} keeps its own copy of {name}"
            );
        }
    }
    assert!(read("src/design/cut_meets/tests.rs").contains("const PENTALUME_FREED"));
    assert!(read("src/design/cut_meets/place_tests.rs").contains("const PENTALUME_REISSUE"));
    assert!(!read("src/design/cut_meets/tests.rs").contains("const PENTALUME:"));
}

/// Every `.rs` file below `dir`, read as text, with its path.
fn rust_sources(dir: &Path, out: &mut Vec<(String, String)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("the source folder can be read")
        .map(|entry| entry.expect("a folder entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = std::fs::read_to_string(&path).expect("the file is UTF-8");
            out.push((path.display().to_string(), text));
        }
    }
}

/// How many lines of `text` define the item `keyword name` (`fn name(`, `struct Name<`, ...),
/// whatever its visibility.
fn definitions(text: &str, keyword: &str, name: &str) -> usize {
    let marker = format!("{keyword} {name}");
    text.lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            let item = trimmed
                .strip_prefix("pub(crate) ")
                .or_else(|| trimmed.strip_prefix("pub(super) "))
                .or_else(|| trimmed.strip_prefix("pub "))
                .unwrap_or(trimmed);
            item.strip_prefix(&marker)
                .is_some_and(|rest| rest.starts_with(['(', '<', ' ', '{']))
        })
        .count()
}

/// The test helpers of the rough planner live once under `src/rough_plan`: the clipped
/// table builder, the two catalogue helpers, the class counter, the timer, the brute-force
/// enumeration of the shaped DP and the leaf count of a tree (a method of `Tree`, not a copy in a
/// test).
#[test]
fn the_rough_planner_test_helpers_are_defined_once() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources = Vec::new();
    rust_sources(&base.join("src/rough_plan"), &mut sources);
    assert!(
        sources.len() > 50,
        "the scan found only {} files",
        sources.len()
    );
    let count = |keyword: &str, name: &str| -> usize {
        sources
            .iter()
            .map(|(_, text)| definitions(text, keyword, name))
            .sum()
    };
    for name in [
        "clipped_for",
        "two_designs",
        "two_hulls",
        "class_counts",
        "timed",
        "leaf_count",
    ] {
        assert_eq!(
            count("fn", name),
            1,
            "fn {name} is not defined exactly once"
        );
    }
    for name in ["clipped_with_mesh", "designs", "hulls"] {
        assert_eq!(
            count("fn", name),
            0,
            "fn {name} is a copy of a shared helper"
        );
    }
    assert_eq!(
        count("struct", "Brute"),
        1,
        "struct Brute is not defined exactly once"
    );
}

/// The shaped planner exports names and not modules. No module of `shaped` is `pub mod`,
/// the lane runner that the block planner and the pipeline share lives in `rough_plan` and not in
/// `shaped`, and `caliper_extents` does not leak a crate-private type.
#[test]
fn the_shaped_planner_exports_names_not_modules() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(base.join(file)).expect("the file is UTF-8");
    let shaped_mod = read("src/rough_plan/shaped/mod.rs");
    let public: Vec<&str> = shaped_mod
        .lines()
        .filter(|line| line.starts_with("pub mod "))
        .collect();
    assert!(public.is_empty(), "shaped has public modules: {public:?}");
    assert!(
        !base.join("src/rough_plan/shaped/parallel.rs").exists(),
        "the lane runner is still in shaped"
    );
    assert!(
        base.join("src/rough_plan/parallel.rs").is_file(),
        "the lane runner is not in rough_plan"
    );
    assert!(
        read("src/rough_plan/shaped/rows.rs")
            .lines()
            .all(|line| !line.starts_with("pub fn caliper_extents")),
        "caliper_extents is public again"
    );
}

/// `same_authoring` compares the two designs by reference: its body copies neither of
/// them, and it names every field (no `..` in a pattern), so a new field must be compared or
/// skipped before the code compiles.
#[test]
fn same_authoring_compares_by_reference() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(base.join("src/meet_preservation/provenance.rs"))
        .expect("the file is UTF-8");
    let start = text
        .find("pub(super) fn same_authoring(")
        .expect("the function exists");
    let rest = &text[start..];
    let body = &rest[..rest.find("\n}\n").expect("the function ends")];
    assert!(
        !body.contains(".clone()") && !body.contains(".to_owned()"),
        "same_authoring copies a design again"
    );
    assert!(
        !body.contains("..,") && !body.contains(".. }"),
        "same_authoring skips fields with `..` instead of naming them"
    );
}

/// `native/tests/custom_material.rs` stays within the 800-line limit (also held
/// by the text rules list, which lists it).
#[test]
fn the_custom_material_native_tests_stay_within_the_line_limit() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lines = std::fs::read_to_string(base.join("src/native/tests/custom_material.rs"))
        .expect("the file is UTF-8")
        .lines()
        .count();
    assert!(lines <= 800, "custom_material.rs has {lines} lines");
}

/// The save-and-reopen helpers (`design_text`, `reopen`, `save_and_open`,
/// `round_trip_snapshot`) are defined once, in `native/tests/fixtures.rs`, and no other test
/// file of that folder defines a function of those names; the local `round_trip` wrappers hand
/// over to them.
#[test]
fn the_native_tests_keep_one_save_and_reopen_helper() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(base.join(file)).expect("the file is UTF-8");
    let fixtures = read("src/native/tests/fixtures.rs");
    let helpers = [
        "fn design_text(",
        "fn reopen(",
        "fn save_and_open(",
        "fn round_trip_snapshot(",
    ];
    for helper in helpers {
        assert!(fixtures.contains(helper), "fixtures.rs lacks {helper}");
    }
    for file in [
        "axis_dispersion",
        "color_variant",
        "custom_material",
        "damaged_and_future_values",
        "dispersion_model",
        "field_round_trips",
        "pattern",
        "refractive_index",
        "relations",
        "untouched_notes",
    ] {
        let path = format!("src/native/tests/{file}.rs");
        let text = read(&path);
        for helper in helpers {
            assert!(!text.contains(helper), "{path} keeps its own {helper}");
        }
    }
    for file in ["axis_dispersion", "dispersion_model", "pattern"] {
        assert!(
            read(&format!("src/native/tests/{file}.rs"))
                .contains("round_trip_snapshot(NAME, snapshot)"),
            "{file}.rs does not hand its round trip to the shared helper"
        );
    }
    assert!(
        read("src/native/tests/color_variant.rs").contains("reopen(design).design.material"),
        "color_variant.rs does not hand its round trip to the shared helper"
    );
}

/// The meet-design helper `design_with_real_meet_structure` is defined once, in
/// `design/tests/fixtures.rs`; the optimizer tests take it from there by a `use`.
#[test]
fn the_meet_design_helper_is_defined_once() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |file: &str| std::fs::read_to_string(base.join(file)).expect("the file is UTF-8");
    let definition = "fn design_with_real_meet_structure(";
    assert!(read("src/design/tests/fixtures.rs").contains(definition));
    for file in [
        "src/design/tests/large_fixture_speed.rs",
        "src/optimize/tests/fixtures.rs",
        "src/optimize/tests/timing_axial.rs",
        "src/optimize/tests/cost_probe.rs",
    ] {
        assert!(
            !read(file).contains(definition),
            "{file} keeps its own copy of the meet-design helper"
        );
    }
    assert!(
        read("src/optimize/tests/fixtures.rs")
            .contains("use crate::design::tests::fixtures::design_with_real_meet_structure;")
    );
}

/// With the behavioural test `the_plan_fit_ranks_by_the_ruled_value_not_the_
/// unruled_volume` in `pipeline/tests_stages.rs`: no non-test file of the whole plan pipeline
/// folder calls the unruled fit entries `fit_single_stones` or `fit_single_stones_with`; the
/// plain and the shaped plan fit through the by-rule lanes.
#[test]
fn the_plan_pipeline_never_calls_the_unruled_fit_entries() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources = Vec::new();
    rust_sources(&base.join("src/rough_plan/pipeline"), &mut sources);
    let production: Vec<_> = sources
        .iter()
        .filter(|(path, _)| !path.contains("tests_"))
        .collect();
    assert!(
        production.len() >= 4,
        "the scan found {} files",
        production.len()
    );
    for (path, text) in &production {
        for entry in ["fit_single_stones(", "fit_single_stones_with("] {
            assert!(
                !text.contains(entry),
                "{path} calls the unruled entry {entry}"
            );
        }
    }
    for name in ["plain.rs", "shaped.rs"] {
        assert!(
            production.iter().any(|(path, text)| path.ends_with(name)
                && text.contains("fit_single_stones_by_rule_lanes(")),
            "{name} does not fit through the by-rule lanes"
        );
    }
}

/// `GirdleLevel::thickness_range` has no product caller, so it carries the
/// test-support gate; every existing caller (crate tests) compiles under it.
#[test]
fn the_girdle_thickness_range_is_test_support() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(base.join("src/design/girdle_level.rs")).expect("source");
    let at = text.find("pub const fn thickness_range").expect("the item");
    let before = &text[..at];
    let attrs = &before[before.rfind("\n\n").unwrap_or(0)..];
    assert!(
        attrs.contains("#[cfg(any(test, feature = \"test-fixtures\"))]"),
        "thickness_range lacks the test-support gate"
    );
}

/// The position-wise comparison of two designs' tiers (equal tier count and
/// one getter equal at every index) is written once, in `Design::positions_eq`; the frosting,
/// surface, meet pick and relation checks and `tier_ids_eq` call it and keep no copy.
#[test]
fn the_position_wise_tier_comparison_is_written_once() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources = Vec::new();
    rust_sources(&base.join("src/design"), &mut sources);
    let copies: Vec<_> = sources
        .iter()
        .filter(|(path, _)| !path.contains("tests"))
        .map(|(path, text)| {
            (
                path,
                text.matches("self.tiers.len() == other.tiers.len()")
                    .count(),
            )
        })
        .filter(|(_, count)| *count > 0)
        .collect();
    assert_eq!(copies.len(), 1, "the comparison body occurs in {copies:?}");
    assert_eq!(copies[0].1, 1);
    assert!(copies[0].0.ends_with("mod.rs"), "{copies:?}");
}
