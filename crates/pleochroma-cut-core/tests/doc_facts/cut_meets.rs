//! Doc facts of `pleochroma-cut-core`, `cut_meets` and the module docs: points seen
//! in passing by fix round 3, pinned against the text and code they are about.

use super::doc_before;

const CUT_MEETS: &str = include_str!("../../src/design/cut_meets.rs");
const PICK: &str = include_str!("../../src/design/cut_meets/pick.rs");

/// The module files of `cut_meets.rs` that the file declares with a `mod x;` line, with their
/// source, for the outer-doc rule.
const MODULE_FILES: [(&str, &str); 6] = [
    ("tests", include_str!("../../src/design/cut_meets/tests.rs")),
    (
        "place_tests",
        include_str!("../../src/design/cut_meets/place_tests.rs"),
    ),
    (
        "brute_force_tests",
        include_str!("../../src/design/cut_meets/brute_force_tests.rs"),
    ),
    (
        "shared_tests",
        include_str!("../../src/design/cut_meets/shared_tests.rs"),
    ),
    (
        "timing_snap",
        include_str!("../../src/design/cut_meets/timing_snap.rs"),
    ),
    (
        "timing_walks",
        include_str!("../../src/design/cut_meets/timing_walks.rs"),
    ),
];

/// The docs of `cut_meets`, `pick_corners` and `pick_corners_by_tier` say
/// that the finished stone's solid is built first (by `CutWalk::new`) and the per-tier solids
/// after it, instead of only "one solid per tier" or "one solid".
#[test]
fn the_cost_docs_of_cut_meets_and_pick_corners_name_the_finished_stone_solid() {
    for (text, item) in [
        (CUT_MEETS, "pub fn cut_meets(&self"),
        (PICK, "pub fn pick_corners(&self, solved"),
        (PICK, "pub fn pick_corners_by_tier(&self, solved"),
    ] {
        let doc = doc_before(text, item).join(" ");
        assert!(!doc.is_empty(), "the doc of {item} was not found");
        assert!(
            doc.contains("finished stone's solid first"),
            "the doc of {item} leaves out the finished stone's solid: {doc}"
        );
    }
    // The walk really starts with that solid: `CutWalk::new` builds the finished stone's mesh.
    assert!(
        CUT_MEETS.contains("build_solid_mesh"),
        "CutWalk::new no longer builds the finished stone's solid; the docs need the new fact"
    );
}

/// A module that `cut_meets.rs` declares with `mod x;` has no outer `///`
/// when its file starts with `//!`, since the two merge into one doc paragraph (the known
/// merged-doc warning). `place_tests` carried both; `timing_walks` carries neither.
#[test]
fn no_cut_meets_module_with_an_inner_doc_has_an_outer_doc_on_its_mod_line() {
    let lines: Vec<&str> = CUT_MEETS.lines().collect();
    let mut checked = 0;
    for (name, source) in MODULE_FILES {
        let declaration = format!("mod {name};");
        let at = lines
            .iter()
            .position(|line| *line == declaration)
            .unwrap_or_else(|| panic!("cut_meets.rs does not declare `{declaration}`"));
        let above = lines[..at]
            .iter()
            .rev()
            .map(|line| line.trim())
            .find(|line| !line.starts_with("#["))
            .unwrap_or("");
        let has_outer = above.starts_with("///");
        let has_inner = source.starts_with("//!");
        assert!(
            !(has_outer && has_inner),
            "`{declaration}` has an outer doc and its file starts with `//!`: they merge"
        );
        checked += 1;
    }
    assert_eq!(checked, MODULE_FILES.len());
    assert!(
        MODULE_FILES[1].1.starts_with("//!"),
        "place_tests.rs keeps its inner doc, which is the module's doc"
    );
}
