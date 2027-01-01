//! The distance of the head that the default head shadow stands for.

use pleochroma_vault::model::design_lighting::DEFAULT_HEAD_SHADOW_DEG;

use super::{Fact, Rel, check, doc_before, try_check, values_after};

const VALUES: &str = include_str!("../../src/model/design_lighting/values.rs");

/// Half the width of a head 172 mm wide, in centimeters.
const HEAD_HALF_WIDTH_CM: f64 = 8.6;

/// The row for the doc comment `doc`: the distance it states against the distance at which
/// the head covers the default angle, 8.6 cm / tan(16 degrees) = 29.99 cm.
fn row(doc: &str) -> Fact {
    let distance = HEAD_HALF_WIDTH_CM / f64::from(DEFAULT_HEAD_SHADOW_DEG).to_radians().tan();
    Fact {
        row: "DEFAULT_HEAD_SHADOW_DEG: the distance of the head",
        file: "src/model/design_lighting/values.rs",
        stated: values_after(doc, "a head about "),
        rel: Rel::Equal,
        code: vec![format!("{}", distance.round())],
    }
}

/// Fails when the doc comment names another distance or none, such as the one it named before
/// (the second half puts it back).
#[test]
fn the_default_head_shadow_names_thirty_centimeters() {
    let doc = doc_before(VALUES, "pub const DEFAULT_HEAD_SHADOW_DEG").join(" ");
    check(&[row(&doc)]);
    assert!(doc.contains("a head about 30 cm away"), "{doc}");
    let stale = concat!("a head at arm", "'s length");
    assert!(!doc.contains(stale), "{doc}");
    assert!(try_check(&[row(&format!("`16.0` degrees, {stale}."))]).is_err());
}
