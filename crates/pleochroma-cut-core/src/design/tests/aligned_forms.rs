//! The slice forms `planes_from_solved`, `tier_plane_ranges` and
//! `tier_for_plane_index` panic on a mast list that is not one entry per tier. They stay for
//! tests and for the `pleochroma-ai` crate; production code of every other crate uses the
//! aligned forms (`planes_from_aligned`, `tier_plane_ranges_aligned`,
//! `tier_for_plane_index_aligned`), which cannot panic.

use crate::{
    design::{AlignedMasts, ConstraintTier, Design, ScheduleMeta, hinge::tier_plane_ranges},
    preform::PreformSpec,
};
use std::path::{Path, PathBuf};

/// The crates and apps whose non-test code must not call a slice form.
const IN_SCOPE: [&str; 9] = [
    "crates/pleochroma-editor/src",
    "crates/pleochroma-solid/src",
    "crates/pleochroma-web-core/src",
    "crates/pleochroma-mobile-core/src",
    "crates/pleochroma-cut-core/src",
    "apps/pleochroma-cut/src",
    "apps/pleochroma-cli/src",
    "apps/pleochroma-worker/src",
    "apps/pleochroma-converter/src",
];

/// The files that define the slice forms: their own bodies name each other.
const DEFINITIONS: [&str; 2] = ["design/export/planes.rs", "design/hinge.rs"];

const SLICE_FORMS: [&str; 3] = [
    ".planes_from_solved(",
    "tier_plane_ranges(",
    ".tier_for_plane_index(",
];

/// Whether a folder, or a file without its `.rs`, is a test module by its name.
fn is_test_module(name: &str) -> bool {
    name == "tests" || name.starts_with("tests_") || name.ends_with("_tests")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !is_test_module(&name) && name != "benches" && name != "examples" {
                rust_files(&path, out);
            }
        } else if name
            .strip_suffix(".rs")
            .is_some_and(|stem| !is_test_module(stem))
        {
            out.push(path);
        }
    }
}

/// The non-test code of every in-scope crate has no call of a slice form.
#[test]
fn no_production_code_calls_a_slice_form() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for crate_dir in IN_SCOPE {
        rust_files(&root.join(crate_dir), &mut files);
    }
    assert!(
        files.len() > 200,
        "the walk found only {} files",
        files.len()
    );
    let mut calls = Vec::new();
    for path in &files {
        let normalised = path.to_string_lossy().replace('\\', "/");
        if DEFINITIONS.iter().any(|name| normalised.ends_with(name)) {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        let code = source.split("#[cfg(test)]").next().unwrap_or(&source);
        for (number, line) in code.lines().enumerate() {
            let text = line.trim_start();
            if text.starts_with("//") || text.contains("fn ") {
                continue;
            }
            if SLICE_FORMS.iter().any(|form| line.contains(form)) {
                calls.push(format!("{normalised}:{}: {text}", number + 1));
            }
        }
    }
    assert!(
        calls.is_empty(),
        "production code calls a slice form (use the aligned form):\n{}",
        calls.join("\n")
    );
}

/// The aligned forms agree with the slice forms on a sound mast list, and the proof of
/// alignment is what refuses a list that is not one.
#[test]
fn the_aligned_forms_agree_with_the_slice_forms_and_a_short_list_is_refused() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("the standard round brilliant solves");
    let masts = AlignedMasts::new(&design, &solved).expect("aligned");
    assert_eq!(
        design.planes_from_aligned(&masts),
        design.planes_from_solved(&solved)
    );
    let ranges = tier_plane_ranges(&design, &solved);
    assert_eq!(
        crate::design::hinge::tier_plane_ranges_aligned(&design, &masts),
        ranges
    );
    for plane in 0..=ranges.last().map_or(0, |range| range.end) {
        assert_eq!(
            design.tier_for_plane_index_aligned(&masts, plane),
            design.tier_for_plane_index(&solved, plane)
        );
    }
    assert!(AlignedMasts::new(&design, &solved[..solved.len() - 1]).is_none());
}

/// What `AlignedMasts` guarantees is the length. Masts of a design that does not solve
/// like this one are accepted when the count matches (a mast carries no design identity), and
/// `solves_like` is the question the caller must ask; the same design and a design that
/// solves like it pass.
#[test]
fn aligned_masts_prove_the_length_only_and_solves_like_tells_the_designs_apart() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("the standard round brilliant solves");
    let mut other = design.clone();
    other.tiers[1].angle_deg += 1.0;
    assert_eq!(other.tiers.len(), design.tiers.len());
    assert!(
        !design.solves_like(&other),
        "the fixture is a different stone"
    );
    assert!(
        AlignedMasts::new(&other, &solved).is_some(),
        "the length is all the proof carries"
    );
    let same = design.clone();
    assert!(design.solves_like(&same));
    assert!(AlignedMasts::new(&same, &solved).is_some());
    let own = design.solve_aligned().expect("solves");
    assert_eq!(own.as_slice().len(), design.tiers.len());
}
