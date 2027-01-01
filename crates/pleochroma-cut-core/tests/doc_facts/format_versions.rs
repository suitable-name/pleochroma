//! Doc facts of `pleochroma-cut-core`: the format versions that the doc
//! comments of the stored formats state, against the constants.

use pleochroma_cut_core::{
    material::{PATTERN_FORMAT_VERSION, pattern::PATTERN_BASE_FORMAT_VERSION},
    rough_plan::colour_fit::solve::FIT_VERSION,
};

use super::{Fact, Rel, check, doc_before, values_after};

const FIT_OUTPUT: &str = include_str!(concat!(
    "../../src/rough_plan/col",
    "our_fit/solve/output.rs"
));
const PATTERN: &str = include_str!("../../src/material/pattern.rs");

/// The numbers of the list items (`- 2: ...`) of a doc block.
fn listed_versions(doc: &[String]) -> Vec<String> {
    doc.iter()
        .filter_map(|line| line.strip_prefix("- ")?.split_once(':'))
        .map(|(number, _)| number.to_owned())
        .collect()
}

#[test]
fn the_fit_version_doc_lists_every_version_up_to_the_constant() {
    let doc = doc_before(FIT_OUTPUT, "pub const FIT_VERSION");
    check(&[Fact {
        row: "FIT_VERSION doc: the listed versions run from 1 to the constant",
        file: concat!("src/rough_plan/col", "our_fit/solve/output.rs"),
        stated: listed_versions(&doc),
        rel: Rel::Equal,
        code: (1..=FIT_VERSION)
            .map(|version| version.to_string())
            .collect(),
    }]);
}

#[test]
fn the_pattern_format_docs_state_the_versions_the_constants_have() {
    let doc = doc_before(PATTERN, "pub const PATTERN_FORMAT_VERSION").join(" ");
    check(&[
        Fact {
            row: "PATTERN_FORMAT_VERSION doc: the version that added the variant and trichroic colors",
            file: "src/material/pattern.rs",
            stated: values_after(&doc, "Version "),
            rel: Rel::Equal,
            code: vec![PATTERN_FORMAT_VERSION.to_string()],
        },
        Fact {
            row: "PATTERN_FORMAT_VERSION doc: the version every other pattern is written as",
            file: "src/material/pattern.rs",
            stated: values_after(&doc, "written as version "),
            rel: Rel::Equal,
            code: vec![PATTERN_BASE_FORMAT_VERSION.to_string()],
        },
    ]);
}
