//! What is read before the body: the format key, the version and what a plan declares.

use super::super::{
    dto::{CURRENT_SCHEMA_VERSION, SavedPlanDto},
    fixtures::{MINIMAL_HEADER, expect_error, plain_block, sample_layout, write},
    format::payload_version_of,
};
use crate::rough_plan::{PrimitivePose, PrimitiveShape, primitive_mesh};

#[test]
fn a_newer_version_is_reported_before_the_body_is_read() {
    // The newest version is 7, so 8 is a newer one.
    let error = expect_error("format = \"pleochroma-rough-plan\"\nversion = 8\n");
    assert!(error.contains("newer Pleochroma"), "{error}");
    assert!(error.contains("reads up to 7"), "{error}");

    // A body this build could not read is not a reason to hide that.
    let error = expect_error(
        "format = \"pleochroma-rough-plan\"\nversion = 99\n[rough]\nshape = \"torus\"\n",
    );
    assert!(error.contains("newer Pleochroma"), "{error}");
    assert!(error.contains("99"), "{error}");

    let error = expect_error("format = \"pleochroma-rough-plan\"\nversion = 0\n");
    assert!(error.contains("version"), "{error}");
}

#[test]
fn the_header_version_is_what_a_stored_plan_records() {
    assert_eq!(payload_version_of(MINIMAL_HEADER), Some(1));
    assert_eq!(
        payload_version_of(&write(&plain_block(), &[])),
        Some(1),
        "a plan declares the oldest version that holds its content"
    );
    assert_eq!(payload_version_of("not a plan"), None);
    assert_eq!(payload_version_of("format = \"x\"\n"), None);
}

#[test]
fn a_plan_declares_the_oldest_version_that_holds_its_content() {
    assert_eq!(payload_version_of(&write(&plain_block(), &[])), Some(1));

    let shell = primitive_mesh(
        PrimitiveShape::Sphere { radius_mm: 2.0 },
        PrimitivePose::at([5.0, 6.0, 5.0]),
    )
    .expect("a sphere");
    let included = plain_block()
        .with_inclusions_added(&[shell], 0.0)
        .expect("the inclusion fits the rough");
    assert_eq!(payload_version_of(&write(&included, &[])), Some(6));

    let mut doc: SavedPlanDto = toml::from_str(&write(&plain_block(), &[sample_layout()]))
        .expect("the document parses");
    doc.layouts[0].locked_tail = doc.layouts[0].stones.split_off(2);
    assert_eq!(doc.content_version(), 7);
    assert_eq!(CURRENT_SCHEMA_VERSION, 7);
}

#[test]
fn a_wrong_format_is_reported_even_when_the_file_is_truncated() {
    let error = expect_error(
        "format = \"other-app-plan\"\nversion = 1\nname = \"x\"\n[rough]\nbase = \"blo",
    );
    assert!(error.contains("other-app-plan"), "{error}");
    assert!(error.contains("format"), "{error}");

    let error = expect_error("version = 1\nname = \"x\"\n");
    assert!(error.contains("'format' key is missing"), "{error}");

    let error = expect_error(&format!("{MINIMAL_HEADER}[rough"));
    assert!(
        error.starts_with("The rough plan is incomplete or malformed"),
        "{error}"
    );

    let error = expect_error("format = \"pleochroma-rough-plan\"\nname = \"x\"\n");
    assert!(error.contains("'version' key is missing"), "{error}");
}
