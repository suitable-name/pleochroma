//! Doc facts of `pleochroma-cut-core`, `from_table_row`. The rows of the edit and planner facts are
//! in `planner_and_edits.rs`.

use super::{Fact, Rel, check, values_after};

const TABLE_ROW: &str = include_str!("../../src/design/concave/table_row.rs");
const CONCAVE: &str = include_str!("../../src/design/export/concave.rs");

/// The doc of `ConcaveTier::from_table_row` links the resolver that exists,
/// `resolve_tiers_on_planes_in` (a public function of the concave export, re-exported by
/// `crate::design`), not the superseded `resolve_tiers_on_planes`.
#[test]
fn the_table_row_doc_links_a_resolver_that_exists() {
    check(&[Fact {
        row: "ConcaveTier::from_table_row doc: the resolver it links",
        file: "src/design/concave/table_row.rs",
        stated: values_after(TABLE_ROW, "[`crate::design::resolve_"),
        rel: Rel::AllIn,
        code: values_after(CONCAVE, "pub fn resolve_"),
    }]);
    assert!(
        !TABLE_ROW.contains("[`crate::design::resolve_tiers_on_planes`]"),
        "the doc links the superseded resolver"
    );
}
