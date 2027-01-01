//! The rules test of the zones module.

use std::path::Path;

use super::HELD_TO_THE_TEXT_RULES;

/// The lines of the function `name` in `text`: from its `fn` line to the closing brace at the
/// same indentation. `None` when the function is not found.
fn function_lines(text: &str, name: &str) -> Option<usize> {
    let marker = format!("fn {name}");
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|line| {
        let trimmed = line.trim_start();
        let item = trimmed
            .strip_prefix("pub(crate) ")
            .or_else(|| trimmed.strip_prefix("pub "));
        item.unwrap_or(trimmed).starts_with(&marker)
            && item.unwrap_or(trimmed)[marker.len()..].starts_with(['(', '<'])
    })?;
    let indent = lines[start].len() - lines[start].trim_start().len();
    let close = format!("{}}}", " ".repeat(indent));
    let end = lines[start..].iter().position(|line| *line == close)?;
    Some(end + 1)
}

/// The files of the zones module stay under the 800-line limit; the module has no module-wide
/// `too_many_lines` attribute and the functions `apply_with_locks`, `segment_views` and
/// `refine_with` are within 100 lines; the items with no user outside the crate are not
/// re-exported; no lint attribute is in the files of the module; and no output or comment
/// points at a planning document.
///
/// `tests/zoning_validation/main.rs` carries no crate-level lint attribute (nor
/// an expectation): the loop over `"tests/zoning_validation/main.rs"` and the other files below
/// refuses `#![allow(`, `#[allow(` and `#[expect(`.
#[test]
fn the_zones_module_is_split_and_its_internals_are_not_public() {
    check_sizes_and_reexports();
    check_no_lint_attributes();
    check_rig_has_one_consumer();
}

/// The text of `file`, a path relative to the crate.
fn read(file: &str) -> String {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(base.join(file)).expect("the file is UTF-8")
}

/// The file sizes, the function sizes and the re-exports of the zones module.
fn check_sizes_and_reexports() {
    for file in [
        fit!("zones/fit.rs"),
        fit!("zones/suggest.rs"),
        fit!("zones/tests.rs"),
        "tests/zoning_validation/recovery.rs",
        "tests/zoning_validation/synth.rs",
    ] {
        assert!(
            HELD_TO_THE_TEXT_RULES.contains(&file),
            "{file} is not held to the text rules"
        );
        let lines = read(file).lines().count();
        assert!(lines <= 800, "{file} has {lines} lines, the limit is 800");
    }
    let zones_mod = read(fit!("zones/mod.rs"));
    assert!(
        !zones_mod.contains("too_many_lines"),
        "the zones module carries a module-wide too_many_lines allow again"
    );
    for (file, name) in [
        (fit!("zones/edit.rs"), "apply_with_locks"),
        (fit!("zones/segment.rs"), "segment_views"),
        (fit!("zones/refine.rs"), "refine_with"),
    ] {
        let lines = function_lines(&read(file), name).expect("the function exists");
        assert!(lines <= 100, "{name} has {lines} lines, the limit is 100");
    }
    for name in [
        "surface_traces",
        "SurfaceTrace",
        "segment_views",
        "refine_with",
        "Evaluation",
        "free_parameters",
    ] {
        let reexport = zones_mod.lines().any(|line| {
            line.contains(name)
                && !line.trim_start().starts_with("//")
                && !line.trim_start().starts_with("mod ")
        });
        assert!(
            !reexport,
            "zones re-exports {name}, which nothing outside the crate uses"
        );
    }
    assert!(
        !read("src/rough_plan/zoned_plan/mod.rs")
            .lines()
            .any(|line| line.starts_with("pub ") && line.contains("candidate_poses")),
        "zoned_plan re-exports candidate_poses"
    );
}

/// No lint attribute is in the files of the module.
fn check_no_lint_attributes() {
    let lint = format!("#[{}(", "allow");
    let expectation = format!("#[{}(", "expect");
    let inner = format!("#![{}(", "allow");
    for file in [
        "tests/zoning_validation/main.rs",
        "tests/zoning_validation/synth.rs",
        "tests/zoning_validation/timing_bench.rs",
        "tests/zoning_validation/synth/jpeg.rs",
        fit!("zones/segment.rs"),
        fit!("zones/overlay.rs"),
        fit!("zones/edit.rs"),
        fit!("zones/fit.rs"),
        fit!("zones/suggest.rs"),
        fit!("zones/geometry.rs"),
        fit!("zones/fit/radial.rs"),
    ] {
        let text = read(file);
        assert!(
            !text.contains(&lint) && !text.contains(&expectation) && !text.contains(&inner),
            "{file} carries a lint attribute"
        );
    }
}

/// The synthetic rig has one consumer, the `zoning_validation` target: no `[[example]]` entry
/// (an include of it by `#[path]` is refused by the path-attribute rule of `rules/main.rs`); and
/// no output or comment points at a planning document.
fn check_rig_has_one_consumer() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = read("Cargo.toml");
    assert!(
        !manifest.contains("zoning_bench"),
        "the manifest still lists the zoning_bench example"
    );
    assert!(
        !base.join("examples/zoning_bench.rs").exists(),
        "examples/zoning_bench.rs still exists"
    );
    assert!(
        read("tests/zoning_validation/main.rs").contains("mod timing_bench;"),
        "the timing tool is not a module of the zoning_validation target"
    );
    for file in [
        "tests/zoning_validation/recovery.rs",
        "tests/zoning_validation/timing_bench.rs",
    ] {
        assert!(
            !read(file).contains("plan section") && !read(file).contains("(plan 10"),
            "{file} points at a planning document"
        );
    }
}
