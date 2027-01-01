//! The warning texts a user reads carry no internal list index, and the facet size
//! they print is the size of a square, not a width.

use crate::{design::TierId, manufacturability::ManufacturabilityWarning};

/// An index into an internal list (the combined plane list, the stone's vertices, the
/// expanded tool list) that no table shows: it must not reach the text.
const INTERNAL_INDEX: usize = 98_765;

/// The tool, meet, overlap and sliver variants name a tier and placement (or nothing, where
/// they have neither) and never the internal facet, vertex or tool-list number they carry.
#[test]
fn concave_warning_texts_leave_out_internal_list_indices() {
    let warnings = [
        ManufacturabilityWarning::ToolBreaksThrough {
            tier: 1,
            placement: 2,
            facet: INTERNAL_INDEX,
        },
        ManufacturabilityWarning::ToolRemovesMeet {
            tier: 1,
            placement: 2,
            vertex: INTERNAL_INDEX,
        },
        ManufacturabilityWarning::ToolsOverlap {
            a: INTERNAL_INDEX,
            b: INTERNAL_INDEX + 1,
        },
        ManufacturabilityWarning::ConcaveSliver {
            facet: INTERNAL_INDEX,
        },
    ];
    for warning in &warnings {
        let text = warning.to_string();
        assert!(!text.contains("98765"), "{text}");
        assert!(!text.contains("98766"), "{text}");
    }
    let through = warnings[0].to_string();
    assert!(through.contains("concave tier 2 placement 3"), "{through}");
    let meet = warnings[1].to_string();
    assert!(meet.contains("concave tier 2 placement 3"), "{meet}");
    // The number stays on the variant for the 3D view's highlight.
    assert_eq!(warnings[0].facet_plane_index(), Some(INTERNAL_INDEX));
}

/// The undersized-facet text names what it measures: the side of a square of the facet's
/// area, as a percentage of the stone's width. A long, narrow facet is reported by its narrow
/// side, so the text must not say the facet "spans" that width.
#[test]
fn an_undersized_facet_text_says_it_is_the_size_of_a_square() {
    let warning = ManufacturabilityWarning::UndersizedFacet {
        tier_index: 0,
        tier_id: TierId(1),
        tier_name: "C1".to_owned(),
        facet_plane_index: 7,
        area: 0.0004,
        threshold: 0.01,
        width_axis: 2.0,
    };
    let text = warning.to_string();
    assert!(text.contains("the size of a square 1.00%"), "{text}");
    assert!(text.contains("below the 5.00% minimum"), "{text}");
    assert!(!text.contains("spans"), "{text}");
    assert!(!text.contains('7'), "no internal facet number: {text}");
}
