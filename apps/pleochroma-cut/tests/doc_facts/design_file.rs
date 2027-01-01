//! The developer page of the design file, held against the writer's versions and limits.

use pleochroma_cut_test_support::markdown::Page;
use pleochroma_formats::native::design::{
    DESIGN_VERSION, DESIGN_VERSION_CONCAVE, DESIGN_VERSION_MEET_PICKS, DESIGN_VERSION_PLANES,
    DESIGN_VERSION_RELATIONS, DESIGN_VERSION_TARGET_KINDS, MAX_ATTACHMENT_BYTES,
};
use pleochroma_rules::{Fact, Rel, check_facts, values_after};

/// The numbers a page states as "up to N MiB".
fn mebibyte_limits(text: &str) -> Vec<String> {
    values_after(text, "up to ")
        .into_iter()
        .filter(|value| text.contains(&format!("up to {value} MiB")))
        .collect()
}

#[test]
fn the_version_table_of_the_design_file_is_the_one_the_writer_uses() {
    let page = Page::open("docs/design-file.md");
    let rows = page.table("File Versions");
    let versions = [
        DESIGN_VERSION,
        DESIGN_VERSION_CONCAVE,
        DESIGN_VERSION_RELATIONS,
        DESIGN_VERSION_PLANES,
        DESIGN_VERSION_MEET_PICKS,
        DESIGN_VERSION_TARGET_KINDS,
    ];
    let limit = vec![(MAX_ATTACHMENT_BYTES / (1024 * 1024)).to_string()];
    let carries =
        Page::topic("11-saving-and-file-formats#what-a-psdd-file-carries-besides-the-design");
    check_facts(&[
        Fact {
            row: "the file versions",
            file: "design-file.md",
            stated: rows.iter().skip(1).map(|row| row[0].clone()).collect(),
            rel: Rel::Equal,
            code: versions.iter().map(ToString::to_string).collect(),
        },
        Fact {
            row: "the attachment limit of the developer page",
            file: "design-file.md",
            stated: mebibyte_limits(page.flat()),
            rel: Rel::Equal,
            code: limit.clone(),
        },
        Fact {
            row: "the attachment limit of the manual",
            file: "11-saving-and-file-formats.md",
            stated: mebibyte_limits(&carries),
            rel: Rel::Equal,
            code: limit,
        },
    ]);
    // Row 0 is the header, so a version's number is its row.
    for (version, said) in [(3, "relation"), (6, "center point")] {
        assert!(rows[version][1].contains(said), "{:?}", rows[version]);
    }
}
