//! Doc facts of `pleochroma-cut-core`: the texts that state a fact the code decides.
//!
//! This file is the hub. A row ([`Fact`]) names the text it reads (`file`), the values the text
//! states (`stated`, read out of the text with the helpers below) and the values the code has
//! (`code`). [`check`] fails a row whose pattern found nothing, so a text that drifts away from
//! the pattern cannot pass unnoticed, and a row whose stated and code values differ.
//!
//! The rows live in area modules, one file per area in `tests/doc_facts/<area>.rs`. An
//! integration test target is one crate whose root is this file (`tests/doc_facts/main.rs`), so
//! each area module is declared here with `mod <area>;` below the marker line; the
//! text of a row is read with `include_str!`, relative to the area file (`../../src/...`). A lane
//! adds its module line and its rows; it never edits another area's file.
//!
//! The two tests at the end of this file are about the offset of the index wheel: they read
//! `tier.rs` with `include_str!` and pin what the offset doc may and may not say.

pub use pleochroma_rules::{Fact, Rel, check_facts as check, doc_before, values_after};

// areas: lanes add one mod line below this line
mod crate_docs;
mod optimizer;
mod examples;
mod light_model;
mod cut_meets;
mod color_fit;
mod source_tree;
mod corpus_probe;
mod asc_import;
mod shared_fixtures;
mod zoning_validation;
mod concave_table_row;
mod planner_and_edits;
mod file_lengths;
mod format_versions;
mod design_file;


const TIER: &str = include_str!("../../src/design/tier.rs");

/// The doc block of the `gear_index_offset` field, as one string.
fn offset_field_doc() -> String {
    let mut doc = Vec::new();
    let mut lines = TIER.lines();
    for line in lines.by_ref() {
        if line.trim() == "pub gear_teeth: i32," {
            break;
        }
    }
    for line in lines {
        let trimmed = line.trim();
        if trimmed.starts_with("pub gear_index_offset") {
            break;
        }
        doc.push(trimmed.trim_start_matches("///").trim());
    }
    doc.join(" ")
}

/// The offset of the index wheel is counted in teeth, not in degrees. The field doc says
/// so, keeps the formula and the stored key, and uses the word "degrees" only to deny it and
/// for the worked example of what an offset of 3 turns on a 96 gear.
#[test]
fn the_gear_index_offset_doc_says_teeth_not_degrees() {
    let doc = offset_field_doc();
    assert!(
        doc.contains(
            "Offset of the index wheel, in teeth (not an angle, neither degrees nor radians)"
        ),
        "the field doc lost its statement that the offset is in teeth: {doc}"
    );
    assert!(
        doc.contains("phi = 2 pi (index + offset) / teeth"),
        "the field doc lost the azimuth formula: {doc}"
    );
    assert!(
        doc.contains("An offset of 3 on a 96 gear turns every facet by 11.25 degrees."),
        "the field doc lost its worked example: {doc}"
    );
    assert!(
        doc.contains("under the key `gear_reference_angle`"),
        "the field doc lost the stored key: {doc}"
    );
    let rest = doc
        .replace("neither degrees nor radians", "")
        .replace("turns every facet by 11.25 degrees", "");
    assert!(
        !rest.to_lowercase().contains("degree"),
        "the field doc calls the index offset degrees: {doc}"
    );
}

/// No other comment of the file that speaks of the index offset calls it degrees.
#[test]
fn no_other_comment_in_the_tier_file_calls_the_index_offset_degrees() {
    for (number, line) in TIER.lines().enumerate() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("//") {
            continue;
        }
        let lower = trimmed.to_lowercase();
        let about_offset = lower.contains("gear_index_offset") || lower.contains("index offset");
        if about_offset && lower.contains("degree") {
            let allowed =
                lower.contains("neither degrees nor radians") || lower.contains("11.25 degrees");
            assert!(
                allowed,
                "tier.rs:{} calls the index offset degrees: {trimmed}",
                number + 1
            );
        }
    }
}
