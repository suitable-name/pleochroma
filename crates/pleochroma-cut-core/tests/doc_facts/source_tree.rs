//! Points about the source tree: no stray copy and no blocking solve.

use std::path::{Path, PathBuf};

/// Every file below `dir` (folders walked in name order).
pub(super) fn files_below(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("the folder can be read")
        .map(|entry| entry.expect("a folder entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files_below(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// An editor's temporary copy of a source file (`render_effects.rs.tmp.21952.
/// c0bd9ae6cbae`) must not sit in the source tree: no file below `src` has `.tmp.` in its name.
#[test]
fn no_temporary_copy_of_a_file_sits_in_the_source_tree() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    files_below(&src, &mut files);
    assert!(
        files.len() > 100,
        "the scan found only {} files",
        files.len()
    );
    let stray: Vec<String> = files
        .iter()
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().contains(".tmp."))
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(stray.is_empty(), "stray temporary files in src: {stray:?}");
}

/// The library offers no blocking color solve: the solver
/// module has the cancellable `solve_physics_with` and no `solve_blocking`, and nothing in the
/// workspace calls one, so no public API is kept for a single test caller.
#[test]
fn the_color_solver_offers_no_blocking_solve() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let solver = crates.join("pleochroma/src/optics/chromophore/solver.rs");
    if !solver.is_file() {
        pleochroma_vault::test_designs::report_skip(
            "the_color_solver_offers_no_blocking_solve: the sibling crate `pleochroma` is not in \
             this checkout",
        );
        return;
    }
    let text = std::fs::read_to_string(&solver).expect("the file is UTF-8");
    assert!(
        text.contains("pub fn solve_physics_with("),
        "the cancellable solve the test relies on is gone"
    );
    let mut files = Vec::new();
    files_below(&crates.join("pleochroma/src"), &mut files);
    files_below(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    for path in files
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
    {
        let text = std::fs::read_to_string(path).expect("the file is UTF-8");
        assert!(
            !text.contains("solve_blocking"),
            "{} names a blocking color solve",
            path.display()
        );
    }
}

/// The doc of the orientation quaternion states what the type is. `Quat` is
/// `pub` inside the private `orient` module, so the doc must not call it private, and it says
/// the tables hold unit quaternions (the norm test in `fit/tests_search.rs` pins the numbers,
/// this row pins the text).
#[test]
fn the_quat_doc_does_not_call_a_pub_type_private() {
    let text = include_str!("../../src/rough_plan/fit/orient.rs");
    let doc = super::doc_before(text, "pub struct Quat").join(" ");
    assert!(!doc.is_empty(), "the doc of `Quat` was not found");
    assert!(
        text.contains("pub struct Quat"),
        "the struct is not `pub` any more, so the doc must be rechecked"
    );
    assert!(
        !doc.contains("Private quaternion"),
        "the doc calls a pub type private: {doc}"
    );
    assert!(
        doc.contains("Unit quaternion") && doc.contains("inside the private `orient` module"),
        "the doc lost its statement of what the type is: {doc}"
    );
}
