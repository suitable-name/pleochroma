//! The doc of `tool_line` and the length of a module, pinned against the text and the code.

use super::{Fact, Rel, check, values_after};
use pleochroma_formats::native::design::CONCAVE_FRAME_V0;

const ANGLE: &str = include_str!("../../src/model/angle.rs");
const LOCAL_MOD: &str = include_str!("../../src/local/mod.rs");
const LOCAL_TESTS: &str = include_str!("../../src/local/tests.rs");

/// The doc lines of `text` joined with single spaces, the `///` removed.
fn flat_doc(text: &str) -> String {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("///"))
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The doc of `AngleSetting::tool_line` does not name the one current frame
/// constant of the cut core as the frame of every stored row; it states that the ratios are in
/// the frame of the record's design file and `v0` for a record without one, and that `v0` is the
/// frame the design file format names `CONCAVE_FRAME_V0`.
#[test]
fn the_tool_line_doc_names_the_frame_of_a_record_without_a_design_file() {
    let doc = flat_doc(ANGLE);
    assert!(
        !doc.contains("CONCAVE_FRAME_VERSION"),
        "the doc names the cut core's current frame as the frame of stored rows"
    );
    assert!(
        doc.contains("the frame of the design file of the record"),
        "the doc no longer says whose frame a row is in"
    );
    check(&[Fact {
        row: "AngleSetting::tool_line doc: the frame of a record without a design file",
        file: "src/model/angle.rs",
        stated: values_after(&doc, "), and `"),
        rel: Rel::Equal,
        code: vec![CONCAVE_FRAME_V0.to_owned()],
    }]);
}

/// `local/mod.rs` stays within the 800-line limit because its tests live
/// in the sibling `tests.rs`, declared as `#[cfg(test)] mod tests;`.
#[test]
fn the_local_module_keeps_its_tests_in_a_sibling_file_and_stays_under_the_line_limit() {
    let lines = LOCAL_MOD.lines().count();
    assert!(lines <= 800, "src/local/mod.rs has {lines} lines");
    assert!(
        LOCAL_MOD.contains("#[cfg(test)]\nmod tests;")
            || LOCAL_MOD.contains("#[cfg(test)]\r\nmod tests;"),
        "the tests are not declared as a sibling file"
    );
    assert!(
        !LOCAL_MOD.contains("#[test]"),
        "a test is back inline in src/local/mod.rs"
    );
    assert!(
        LOCAL_TESTS.contains("#[test]"),
        "src/local/tests.rs holds no test"
    );
}
