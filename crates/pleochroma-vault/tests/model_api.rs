//! Tests of the smaller models and API points, through the public API
//! of `pleochroma-vault`.

use pleochroma_vault::{
    local::{ImportKind, ImportStage, import_bytes},
    model::{angle::AngleSetting, detail::FacetingDiagramDetail, entry::DiagramListItem},
};

/// A record the browser stored before `concave_tiers` and `concave_facets` existed still
/// loads, with both at zero.
#[test]
fn a_detail_stored_before_the_concave_counts_existed_still_loads() {
    let old = r#"{"page_url":"","angle_settings_table":[],"attached_files":[]}"#;
    let detail: FacetingDiagramDetail = serde_json::from_str(old).expect("an old record loads");
    assert_eq!(detail.concave_tiers, 0);
    assert_eq!(detail.concave_facets, 0);
    assert!(detail.shape.is_none());
}

/// An angle row stored before `order_index` and the tool fields existed still loads.
#[test]
fn an_angle_row_stored_before_the_order_index_existed_still_loads() {
    let old = r#"{"facet":"P1","angle":"41","index":"96","notes":""}"#;
    let row: AngleSetting = serde_json::from_str(old).expect("an old row loads");
    assert_eq!(row.order_index, 0);
    assert_eq!(row.facet, "P1");
    assert!(row.tool.is_none() && row.tool_line.is_none());
}

/// A list row stored before `ignored`, `updated_at` and `concave_tiers` existed still
/// loads, as not ignored, unstamped and planar.
#[test]
fn a_list_row_stored_before_the_ignored_mark_existed_still_loads() {
    let old = r#"{"id":7,"title":"Old","url":"local://old.asc"}"#;
    let item: DiagramListItem = serde_json::from_str(old).expect("an old row loads");
    assert_eq!(item.id, 7);
    assert!(!item.ignored);
    assert_eq!(item.updated_at, None);
    assert_eq!(item.concave_tiers, 0);
}

/// A failed import is a `std::error::Error`, so a caller can carry it as one, and it reads
/// as the reader's own message.
#[test]
fn an_import_failure_is_an_error_that_reads_as_its_message() {
    let failure = import_bytes("bad.asc", ImportKind::Asc, b"nope", None, |_| {}, |_| {})
        .err()
        .expect("not an .asc");
    assert_eq!(failure.stage, ImportStage::Asc);
    let as_error: &dyn std::error::Error = &failure;
    assert_eq!(as_error.to_string(), failure.message);
    assert!(as_error.source().is_some());
}

/// The text of a source file of this crate with the line endings of the checkout removed.
fn source(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The tolerance for two index positions being one facet is defined
/// once, in `pleochroma-formats` (with the wheel comparison the editor shares); the vault
/// defines none and the surface finish reader takes it from there.
#[test]
fn the_same_index_tolerance_is_defined_in_one_place() {
    let native = source(include_str!("../src/local/native_design.rs"));
    let finish = source(include_str!("../src/local/surface_finish.rs"));
    let definitions = |text: &str| text.matches("const SAME_INDEX_EPSILON").count();
    assert_eq!(definitions(&native) + definitions(&finish), 0);
    assert!(
        finish.contains("native::SAME_INDEX_EPSILON;"),
        "the surface finish reader imports the one definition"
    );
    let wheel = source(include_str!("../../pleochroma-formats/src/native/wheel.rs"));
    assert_eq!(definitions(&wheel), 1, "pleochroma-formats defines it once");
}

/// The docs name what the code has: the design-file reader doc states the `.psdd` rank,
/// no model doc links the private test module or uses `Self::` on a constant or in a module
/// doc, the zoning docs cover `material_zoning` by name, and the manifest names the one gated
/// helper (`apply_imported_extras`; `preview_axis_of_bytes` is not gated, as the code has it).
#[test]
fn the_documentation_names_what_the_code_has() {
    let design_file = source(include_str!("../src/local/design_file.rs"));
    assert!(design_file.contains("`.psdd` design file ranks before all of"));
    let performance = source(include_str!("../src/model/performance.rs"));
    assert!(!performance.contains("crate::db::sqlite::tests"));
    let curves = source(include_str!("../src/model/tilt_curves.rs"));
    assert!(
        !curves
            .lines()
            .any(|line| line.starts_with("//!") && line.contains("Self::"))
    );
    assert!(
        !curves
            .lines()
            .any(|line| line.contains("const ") && line.contains("Self::"))
    );
    let zoning = source(include_str!("../src/db/sqlite/zoning_store.rs"));
    assert!(zoning.contains("A material's zones are keyed by its NAME"));
    let manifest = source(include_str!("../Cargo.toml"));
    assert!(manifest.contains("local::apply_imported_extras"));
    assert!(manifest.contains("local::preview_axis_of_bytes"));
}

/// The solid-hull error enum is `#[non_exhaustive]`, as the project rule asks of an error
/// enum, so a variant can be added without breaking a caller's `match`.
#[test]
fn the_solid_hull_error_is_non_exhaustive() {
    let text = source(include_str!("../src/model/solid_hull.rs"));
    assert!(text.contains("#[non_exhaustive]\npub enum SolidHullError"));
}
