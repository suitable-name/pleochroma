//! The worked example names the segments and fields of the tier form and the Preform tab.

use pleochroma_cut_test_support::markdown::Page;

use super::{WORKED_EXAMPLE, conditions_of, segment_labels};

/// Each step of the worked example names the segment of the Meets row and the field a beginner
/// sees, and the text says which are Advanced.
#[test]
fn the_worked_example_uses_the_segments_of_the_tier_form() {
    let labels = segment_labels(
        "ui/components/editor_inspector/tier_form_tab/meets_rows.slint",
        "Meets",
    );
    assert_eq!(
        labels,
        [
            "Vertex", "Facets", "Center", "Scale", "Depth", "Girdle", "Table", "Vertex", "Facets",
            "Center", "Depth", "Girdle", "Table"
        ]
    );
    for (anchor, value) in [
        ("step-2-the-girdle-add-this-first", "1.0"),
        ("step-3-pavilion-main-facets", "0.56"),
        ("step-4-crown-main-facets", "0.70"),
        ("step-5-the-table", "0.46"),
    ] {
        let step = Page::topic(&format!("{WORKED_EXAMPLE}#{anchor}"));
        for said in ["**Scale**", "**Scale Value**", &format!("`{value}`")] {
            assert!(step.contains(said), "{anchor} {said}: {step}");
        }
    }

    let sg = conditions_of("ui/components/editor_inspector/preform_tab.slint", "SG");
    assert_eq!(sg.len(), 1, "{sg:?}");
    assert!(
        sg[0]
            .iter()
            .any(|condition| condition.contains("root.advanced")),
        "{sg:?}"
    );
    let chapter = Page::topic(WORKED_EXAMPLE);
    for said in [
        "In the Advanced interface the field **SG** beside it",
        "**Why not Vertex?**",
        "was left on **Facets** or **Vertex**",
    ] {
        assert!(chapter.contains(said), "{said}");
    }
    for gone in [
        "Meets list",
        "**Exact Scale Value**",
        "**Center Point**",
        "**Named Facet(s)**",
        "Unspecified Vertex",
        "**Specific Gravity Override**",
    ] {
        assert!(!chapter.contains(gone), "{gone}");
    }
}
