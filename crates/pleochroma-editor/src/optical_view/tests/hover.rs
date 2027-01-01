use super::super::text::{facet_labels, hover_text, pixel_under};
use pleochroma::color::metrics::{ExtinctionReason, OpticalImage, OpticalPixel, RayDetail};

fn map_with(pixel: OpticalPixel) -> OpticalImage {
    OpticalImage {
        width: 1,
        height: 1,
        samples: 1,
        fire_computed: false,
        scint_computed: false,
        energy_computed: true,
        origin: [0, 0],
        pixels: vec![pixel],
        total: OpticalPixel::default(),
    }
}

/// The hover position maps to a pixel through the saturating helper, with the edges of the
/// range handled.
#[test]
fn pixel_under_maps_the_unit_square_and_refuses_everything_outside_it() {
    let wide = OpticalImage {
        width: 4,
        height: 2,
        pixels: vec![OpticalPixel::default(); 8],
        ..map_with(OpticalPixel::default())
    };
    assert_eq!(pixel_under(&wide, 0.0, 0.0), Some(0));
    assert_eq!(pixel_under(&wide, 0.99, 0.99), Some(7));
    assert_eq!(pixel_under(&wide, 0.999_999_94, 0.5), Some(7));
    assert_eq!(pixel_under(&wide, 0.5, 0.0), Some(2));
    for (u, v) in [
        (f32::NAN, 0.5),
        (0.5, f32::NAN),
        (-0.0001, 0.5),
        (1.0, 0.5),
        (0.5, 1.0),
        (f32::INFINITY, 0.5),
        (f32::NEG_INFINITY, 0.5),
        (1.0e30, 0.5),
    ] {
        assert_eq!(pixel_under(&wide, u, v), None, "({u}, {v})");
    }
    let empty = OpticalImage {
        width: 0,
        ..map_with(OpticalPixel::default())
    };
    assert_eq!(pixel_under(&empty, 0.5, 0.5), None);
}

#[test]
fn a_bounce_budget_ray_reads_in_words_and_without_an_exit() {
    let map = map_with(OpticalPixel {
        hits: 1,
        classes: [0, 1, 0, 0],
        centre: RayDetail {
            entry_facet: Some(2),
            exit_facet: None,
            bounces: 10,
            reason: ExtinctionReason::BounceBudget,
        },
        ..OpticalPixel::default()
    });
    let text = hover_text(&map, None, 0, 0.5, 0.5);
    assert!(text.contains("Bounce Budget"), "{text}");
    assert!(!text.contains("BounceBudget"), "{text}");
    assert!(text.contains("Exit No Exit"), "{text}");
    assert!(text.contains("Facet 3 (Center Ray)"), "{text}");
    assert!(text.contains("Fire Not Computed"), "{text}");
    assert!(!text.contains("centre"), "{text}");
}

/// The read-out of a pixel is a hundred times its swing, without a count of poses; a
/// swing of zero is a reading, and a pixel without five poses has none.
#[test]
fn scintillation_reads_as_an_index_only_when_the_map_computed_it() {
    let swinging = OpticalPixel {
        hits: 1,
        classes: [0, 0, 1, 0],
        scint_swing: 0.4,
        scint_poses: 5,
        ..OpticalPixel::default()
    };
    let mut map = map_with(swinging);
    assert!(!hover_text(&map, None, 0, 0.5, 0.5).contains("Scint"));
    map.scint_computed = true;
    let text = hover_text(&map, None, 0, 0.5, 0.5);
    assert!(text.ends_with(" | Scint 40"), "{text}");
    map.pixels[0].scint_swing = 0.0;
    let text = hover_text(&map, None, 0, 0.5, 0.5);
    assert!(text.ends_with(" | Scint 0"), "{text}");
    map.pixels[0].scint_poses = 0;
    let text = hover_text(&map, None, 0, 0.5, 0.5);
    assert!(text.ends_with(" | Scint Not Computed"), "{text}");
}

#[test]
fn positions_outside_the_map_read_empty_and_the_edge_stays_in_range() {
    let map = map_with(OpticalPixel::default());
    assert_eq!(hover_text(&map, None, 0, 1.0, 0.5), "");
    assert_eq!(hover_text(&map, None, 0, -0.1, 0.5), "");
    assert_ne!(hover_text(&map, None, 0, 0.999_999_9, 0.999_999_9), "");
}

/// A facet is named by the tier label the scene registered; a facet without a label, and a
/// concave tool past the plane count, keep their numbered fallbacks.
#[test]
fn facet_names_prefer_the_registered_tier_labels_and_name_concave_tools() {
    let labels = vec!["Table".to_string(), "C1".to_string(), "P1".to_string()];
    assert_eq!(facet_labels(Some(&labels), 4, 2), "P1");
    assert_eq!(
        facet_labels(Some(&labels), 4, 3),
        "Facet 4 (Tier Label Unavailable)"
    );
    assert_eq!(
        facet_labels(Some(&labels), 5, 4),
        "Facet 5 (Tier Label Unavailable)"
    );
    assert_eq!(
        facet_labels(Some(&labels), 4, 4),
        "Concave Tool Surface 1 (Tier Label Unavailable)"
    );
    assert_eq!(
        facet_labels(Some(&labels), 3, 4),
        "Concave Tool Surface 2 (Tier Label Unavailable)"
    );
    assert_eq!(
        facet_labels(Some(&[]), 4, 1),
        "Facet 2 (Tier Label Unavailable)"
    );
    assert_eq!(facet_labels(None, 4, 1), "Facet 2");

    let map = map_with(OpticalPixel {
        hits: 1,
        classes: [0, 1, 0, 0],
        centre: RayDetail {
            entry_facet: Some(1),
            exit_facet: Some(0),
            bounces: 2,
            reason: ExtinctionReason::None,
        },
        ..OpticalPixel::default()
    });
    let text = hover_text(&map, Some(&labels), 4, 0.5, 0.5);
    assert!(text.contains("C1 (Center Ray)"), "{text}");
    assert!(text.contains("Exit Table"), "{text}");
    let text = hover_text(&map, Some(&[]), 4, 0.5, 0.5);
    assert!(
        text.contains("Facet 2 (Tier Label Unavailable) (Center Ray)"),
        "{text}"
    );
}
