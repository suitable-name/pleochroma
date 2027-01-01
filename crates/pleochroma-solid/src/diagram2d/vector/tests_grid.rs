//! The grid over the placed text boxes answers as a scan of every box does, and the
//! leader placement it serves is the placement of that scan.

use super::{
    grid::BoxGrid,
    leaders::{Request, place_leader_labels, place_leader_labels_linear},
    pieces::{label_spots, push_facet_lines, push_inside_labels},
    sizes::{Measurer, TextSizes},
    tests::{config, empty_view, octahedron, pentalume, pentalume_config, print},
    *,
};
use crate::diagram2d::{geometry::TextBox, layout::compute_single_panel_layout};

/// A small deterministic generator of numbers in `0..1` (a linear congruential generator).
struct Numbers(u64);

impl Numbers {
    fn unit(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f32 / 16_777_216.0
    }

    /// A number in `low..low + span`.
    fn between(&mut self, low: f32, span: f32) -> f32 {
        self.unit().mul_add(span, low)
    }
}

/// For boxes and queries from a fixed seed (some of them partly outside the view), the
/// grid says what a scan of every box says, both for a box shared with a candidate and for a
/// segment through a box.
#[test]
fn the_grid_answers_like_a_scan_of_every_box() {
    let mut numbers = Numbers(0x5EED_CAFE);
    let mut grid = BoxGrid::new(560.0, 600.0);
    let mut scan = BoxGrid::new(560.0, 600.0);
    scan.use_linear_scan();
    for _ in 0..60 {
        let area = TextBox {
            centre: (numbers.between(-30.0, 620.0), numbers.between(-30.0, 660.0)),
            half: (numbers.between(3.0, 30.0), numbers.between(3.0, 12.0)),
        };
        grid.insert(area);
        scan.insert(area);
    }
    let (mut overlapping, mut crossing) = (0, 0);
    for _ in 0..600 {
        let candidate = TextBox {
            centre: (numbers.between(-70.0, 700.0), numbers.between(-70.0, 740.0)),
            half: (numbers.between(3.0, 30.0), numbers.between(3.0, 12.0)),
        };
        let expected = scan.any_overlap(candidate);
        assert_eq!(grid.any_overlap(candidate), expected, "{candidate:?}");
        overlapping += usize::from(expected);
        let from = (numbers.between(-70.0, 700.0), numbers.between(-70.0, 740.0));
        let to = (numbers.between(-70.0, 700.0), numbers.between(-70.0, 740.0));
        let expected = scan.any_crossed_by(from, to);
        assert_eq!(grid.any_crossed_by(from, to), expected, "{from:?} {to:?}");
        crossing += usize::from(expected);
    }
    // The comparison is not vacuous: both answers occur.
    assert!(overlapping > 30 && overlapping < 570, "{overlapping}");
    assert!(crossing > 30 && crossing < 600, "{crossing}");
}

/// The leader labels placed with the grid are those placed with the scan, on the
/// crown, profile and pavilion views of the standard fixtures (the placement must not change).
#[test]
fn the_leader_placement_is_the_same_with_the_grid_and_with_the_scan() {
    let octahedron_style = DiagramStyle {
        facet_labels: (0..8).map(|i| format!("F{i}")).collect(),
        ..DiagramStyle::default()
    };
    // Without the library Pentalume is skipped (the skip line is printed) and the octahedron runs.
    let mut fixtures = Vec::new();
    if let Some((mesh, style, print)) = pentalume() {
        fixtures.push((mesh, style, print, pentalume_config()));
    }
    fixtures.push((octahedron(), octahedron_style, print(), config()));
    let mut leader_count = 0;
    for (mesh, style, print, config) in &fixtures {
        for kind in [PanelKind::Crown, PanelKind::Profile, PanelKind::Pavilion] {
            let layout = compute_single_panel_layout(
                mesh,
                config.width,
                config.height,
                kind,
                crate::diagram2d::tests::text_metrics(),
            );
            let pieces = facing_pieces(mesh, &layout, style, Turn::None);
            let mut view = empty_view();
            let sizes = TextSizes::new(view.width, view.height, view.points_per_unit);
            push_facet_lines(&mut view, &pieces);
            let mut measurer = Measurer::new().expect("the font opens");
            let spots = label_spots(
                &pieces,
                style,
                &print.facet_tiers,
                corner_tolerance(&view),
                &mut measurer,
                sizes,
            );
            let fitted = push_inside_labels(&mut view, &pieces, &spots, false);
            if kind.has_index_wheel() {
                let wheel = Wheel {
                    teeth: config.gear_teeth,
                    index_offset: config.gear_index_offset,
                };
                push_index_wheel(&mut view, &layout, wheel, sizes.tooth, &mut measurer);
            }
            let request = Request {
                view: &view,
                layout: &layout,
                pieces: &pieces,
                spots: &spots,
                fitted: &fitted,
                sizes,
            };
            let with_grid = place_leader_labels(&request);
            assert_eq!(with_grid, place_leader_labels_linear(&request), "{kind:?}");
            leader_count += with_grid.len();
        }
    }
    // Some leader labels were placed, so the comparison covers the search.
    assert!(leader_count > 0);
}
