//! Regression tests of the printed views' geometry: facets smaller than the corner tolerance
//! and the edge weight, relaxed rules, stacked leaders, tier identity and non-finite
//! coordinates.

use super::{
    leaders::{LeaderSpace, Seek, Strictness, Taken, tiers_without_label},
    pieces::{inside_convex, label_spots, push_facet_lines},
    shapes::{Hull, TickRing, distance_to_segment},
    sizes::{Measurer, TextSizes},
    tests::{
        config, draw_pieces, empty_view, layout_of, octahedron, piece, print, print_with_tiers,
        square, style_of,
    },
    *,
};
use crate::diagram2d::geometry::TextBox;
use glam::DVec3;

/// A facet whose corners all lie within the corner tolerance has nothing to hold a label.
/// It gets no label inside itself (and none off the page or over its neighbours), but its tier
/// still gets a leader label, which starts at the facet.
#[test]
fn a_facet_smaller_than_the_corner_tolerance_gets_a_leader_label_not_a_stray_inside_label() {
    let pieces = [
        square(0, 180.0, 200.0, 200.0),
        piece(1, vec![(300.0, 300.0), (300.05, 300.0), (300.0, 300.05)]),
    ];
    let style = style_of(&["BIG", "TINY"]);
    let drawn = draw_pieces(
        &pieces,
        &layout_of(PanelKind::Crown),
        &config(),
        &style,
        &print_with_tiers(&[0, 1]),
    )
    .expect("the drawing is finite");
    let tiny: Vec<&VectorLabel> = drawn
        .view
        .labels
        .iter()
        .filter(|label| label.text == "TINY")
        .collect();
    assert_eq!(tiny.len(), 1, "{tiny:?}");
    let leader = drawn
        .leaders
        .iter()
        .find(|leader| leader.label.text == "TINY")
        .expect("the tier gets a leader label");
    assert_eq!(tiny[0], &leader.label, "the one label is the leader's");
    let outside_stone = leader.label.x > 380.0
        || leader.label.x < 180.0
        || leader.label.y > 400.0
        || leader.label.y < 200.0;
    assert!(outside_stone, "{:?}", leader.label);
    let line = leader.line.expect("a leader line");
    assert!(
        (line.from.0 - 300.0).abs() < 0.1 && (line.from.1 - 300.0).abs() < 0.1,
        "{line:?}"
    );
    assert!(drawn.labelled.contains(&TierKey::Id(1)));
}

/// The centroid of a tiny triangle far from the origin lies inside the triangle (the sums
/// of absolute coordinates lose it to the rounding of the products).
#[test]
fn the_screen_centroid_of_a_tiny_triangle_far_from_the_origin_lies_inside_it() {
    let triangle = [
        (300.0, 300.0, 0.0),
        (300.05, 300.0, 0.0),
        (300.0, 300.05, 0.0),
    ];
    let (area, cx, cy) = crate::raster::screen_centroid(&triangle);
    assert!((area - 0.001_25).abs() < 1e-4, "{area}");
    assert!(
        cx >= 300.0 && cy >= 300.0 && (cx - 300.0) + (cy - 300.0) <= 0.0501,
        "({cx}, {cy})"
    );
}

/// A polygon with no edge longer than the tolerance has nothing to test a point against,
/// so no point is inside it.
#[test]
fn no_point_is_inside_a_polygon_of_only_short_edges() {
    let polygon = [
        (300.0, 300.0),
        (300.05, 300.0),
        (300.05, 300.05),
        (300.0, 300.05),
    ];
    assert!(!inside_convex(&polygon, (300.02, 300.02), 0.06));
    assert!(!inside_convex(&polygon, (10.0, 10.0), 0.06));
}

/// A sliver whose two long edges collapse onto the same corners is one edge of one piece,
/// a stretch of the silhouette at outline weight, not an edge two pieces share.
#[test]
fn the_edge_of_a_sliver_piece_prints_at_outline_weight() {
    let mut view = empty_view();
    let sliver = piece(
        0,
        vec![
            (100.0, 100.0),
            (300.0, 100.0),
            (300.0, 100.02),
            (100.0, 100.02),
        ],
    );
    push_facet_lines(&mut view, &[sliver]);
    assert_eq!(view.lines.len(), 1, "{:?}", view.lines);
    assert_eq!(view.lines[0].weight, LineWeight::Outline);
}

/// The leader space of the level test: a stone `200..360` wide and `200..400` tall in a
/// `560 x 600` view, ticks from 250 to 270 around its centre `(280, 300)`, labels of size 20.
fn level_space() -> LeaderSpace {
    let stone = piece(
        0,
        vec![
            (200.0, 200.0),
            (360.0, 200.0),
            (360.0, 400.0),
            (200.0, 400.0),
        ],
    );
    LeaderSpace {
        width: 560.0,
        height: 600.0,
        centre: (280.0, 300.0),
        hull: Hull::of(&[stone]),
        ticks: Some(TickRing {
            inner: 250.0,
            outer: 270.0,
        }),
        size: 20.0,
    }
}

/// One spot of the level test.
struct LevelCase {
    name: &'static str,
    anchor: (f32, f32),
    centre: (f32, f32),
    boxes: Vec<TextBox>,
    leaders: Vec<((f32, f32), (f32, f32))>,
    /// Whether the spot is free at [`Strictness::ALL`], level by level.
    expected: [bool; 7],
}

/// Each strictness level relaxes exactly the rule the docs name and keeps every other:
/// the three rules of a leader's path (its start clear of other starts, no earlier leader through
/// its label, no text across it) are relaxed one level each, in that order, so a spot that needs
/// only the first relaxation is not taken at the level that drops all three.
///
/// Fails when two path rules are relaxed by one level: the three path cases then share an
/// expected array, or the level count is five.
#[test]
fn each_strictness_level_keeps_exactly_its_documented_rules() {
    assert_eq!(Strictness::ALL.len(), 7);
    let space = level_space();
    let half = Measurer::new()
        .expect("the font opens")
        .measure("A", space.size)
        .half;
    let text = |centre: (f32, f32)| TextBox { centre, half };
    let cases = [
        LevelCase {
            name: "a label on the ticks",
            anchor: (280.0, 300.0),
            centre: (540.0, 300.0),
            boxes: vec![],
            leaders: vec![],
            expected: [false, false, true, true, true, true, true],
        },
        LevelCase {
            name: "a label on the stone",
            anchor: (250.0, 250.0),
            centre: (300.0, 300.0),
            boxes: vec![],
            leaders: vec![],
            expected: [false, false, false, true, true, true, true],
        },
        LevelCase {
            name: "a leader across another leader",
            anchor: (280.0, 260.0),
            centre: (280.0, 150.0),
            boxes: vec![],
            leaders: vec![((260.0, 230.0), (300.0, 230.0))],
            expected: [false, true, true, true, true, true, true],
        },
        LevelCase {
            name: "a label over other text",
            anchor: (280.0, 260.0),
            centre: (280.0, 150.0),
            boxes: vec![text((280.0, 150.0))],
            leaders: vec![],
            expected: [false; 7],
        },
        LevelCase {
            name: "a leader across text",
            anchor: (280.0, 260.0),
            centre: (280.0, 150.0),
            boxes: vec![text((280.0, 230.0))],
            leaders: vec![],
            expected: [false, false, false, false, false, false, true],
        },
        LevelCase {
            name: "an earlier leader through the label",
            anchor: (280.0, 260.0),
            centre: (280.0, 150.0),
            boxes: vec![],
            leaders: vec![((250.0, 150.0), (310.0, 150.0))],
            expected: [false, false, false, false, false, true, true],
        },
        LevelCase {
            name: "a leader over the start of another",
            anchor: (280.0, 260.0),
            centre: (280.0, 150.0),
            boxes: vec![],
            leaders: vec![((280.0, 230.0), (400.0, 230.0))],
            expected: [false, false, false, false, true, true, true],
        },
    ];
    for case in cases {
        let mut taken = Taken::new(560.0, 600.0);
        for area in case.boxes {
            taken.add_box(area);
        }
        taken.leaders = case.leaders;
        for (strictness, expected) in Strictness::ALL.into_iter().zip(case.expected) {
            let seek = Seek {
                anchor: case.anchor,
                outward: (0.0, -1.0),
                half,
                strictness,
            };
            assert_eq!(
                space.is_free(&taken, seek, case.centre),
                expected,
                "{} at {strictness:?}",
                case.name
            );
        }
    }
}

/// Two small facets stacked on one outward ray get no shared stem: the inner facet
/// is served after the outer one and its leader keeps clear of the outer leader's start.
#[test]
fn two_stacked_facets_get_leaders_with_no_shared_stem() {
    let pieces = [
        square(0, 180.0, 200.0, 200.0),
        square(1, 277.0, 257.0, 6.0),
        square(2, 277.0, 217.0, 6.0),
    ];
    let style = style_of(&["BIG", "A1", "A2"]);
    let drawn = draw_pieces(
        &pieces,
        &layout_of(PanelKind::Crown),
        &config(),
        &style,
        &print_with_tiers(&[0, 1, 2]),
    )
    .expect("the drawing is finite");
    let lines: Vec<VectorLine> = drawn
        .leaders
        .iter()
        .filter_map(|leader| leader.line)
        .collect();
    assert_eq!(lines.len(), 2, "{:?}", drawn.leaders);
    for (index, first) in lines.iter().enumerate() {
        for second in &lines[index + 1..] {
            for (path, other) in [(first, second), (second, first)] {
                let near = distance_to_segment(other.from, path.from, path.to);
                assert!(
                    near > 1.5,
                    "{path:?} passes {near} from the start of {other:?}"
                );
            }
        }
    }
}

/// Tiers are told apart by their ids, not by their label text: two tiers with one text
/// are two tiers, and a tier with a label inside one facet is labelled whatever the others say.
#[test]
fn two_tiers_with_the_same_label_text_are_told_apart() {
    let pieces = [square(0, 100.0, 100.0, 40.0), square(1, 300.0, 100.0, 40.0)];
    let style = style_of(&["T", "T"]);
    let mut measurer = Measurer::new().expect("the font opens");
    let sizes = TextSizes::new(560.0, 600.0, 0.5);
    let by_id = label_spots(
        &pieces,
        &style,
        &[Some(5), Some(6)],
        0.06,
        &mut measurer,
        sizes,
    );
    let tiers: Vec<TierKey> = by_id.iter().map(|spot| spot.tier.clone()).collect();
    assert_eq!(tiers, vec![TierKey::Id(5), TierKey::Id(6)]);
    // Only the first facet's label went inside: tier 6 still needs a label of its own.
    assert_eq!(
        tiers_without_label(&by_id, &[true, false]),
        vec![TierKey::Id(6)]
    );
    // Without ids the text stands for the tier, and one label serves both facets.
    let by_text = label_spots(&pieces, &style, &[], 0.06, &mut measurer, sizes);
    assert_eq!(
        tiers_without_label(&by_text, &[true, false]),
        Vec::<TierKey>::new()
    );
}

/// A view with a coordinate that is not finite is refused, not printed as `NaN`.
#[test]
fn a_coordinate_that_is_not_finite_is_an_error() {
    let mut mesh = octahedron();
    mesh.rings[0].1[0] = DVec3::new(f64::NAN, 0.0, 0.0);
    assert_eq!(
        render_vector_views(&mesh, &config(), &DiagramStyle::default(), &print()),
        Err(VectorViewError::NotFinite)
    );
    let mut far = octahedron();
    far.rings[0].1[0] = DVec3::new(f64::INFINITY, 0.0, 0.0);
    assert_eq!(
        render_vector_views(&far, &config(), &DiagramStyle::default(), &print()),
        Err(VectorViewError::NotFinite)
    );
}
