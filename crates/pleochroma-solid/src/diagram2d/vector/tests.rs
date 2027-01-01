//! The line drawings: their lines, their labels inside the facets, and the leader labels for the
//! facets that cannot hold one inside, on an octahedron and on Pentalume.

use super::{
    leaders::LEADER_END_GAP_EMS,
    pieces::{inside_convex, interior_of},
    sizes::Measurer,
    tests_template::{template_brilliant, template_config},
    *,
};
use crate::diagram2d::{
    geometry::TextBox, layout::compute_single_panel_layout, render::turned_quarter,
};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::{SolidStatus, build_solid_mesh};
use std::collections::BTreeMap;

/// The scale the tests place their views at: half a point per drawing unit, at which the
/// floor of [`MIN_PRINT_PT`] (12 units) lies below every size the views were first drawn with, so
/// the placement is the one of a view with no floor.
pub(super) const TEST_POINTS_PER_UNIT: f32 = 0.5;

/// The print settings of the tests, without tier ids.
pub(super) fn print() -> PrintSettings {
    PrintSettings::new(TEST_POINTS_PER_UNIT)
}

/// A regular octahedron: four faces up, four down, every vertex on an axis.
pub(super) fn octahedron() -> SolidMesh {
    let k = 1.0 / 3.0f64.sqrt();
    let mut planes: Vec<(DVec3, f64)> = Vec::new();
    for x in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                planes.push((DVec3::new(x, y, z) * k, k));
            }
        }
    }
    match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("the octahedron closes: {other:?}"),
    }
}

pub(super) fn config() -> DiagramConfig {
    DiagramConfig {
        width: 560,
        height: 600,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 4,
        mirror: true,
    }
}

pub(super) fn count(view: &VectorView, weight: LineWeight) -> usize {
    view.lines
        .iter()
        .filter(|line| line.weight == weight)
        .count()
}

/// From above, the octahedron is a square outline (the four equator edges) split by four
/// ridges into the four upper faces; the wheel adds one tick per tooth.
#[test]
fn the_crown_view_of_an_octahedron_is_a_square_with_four_ridges() {
    let style = DiagramStyle {
        facet_labels: (0..8).map(|i| format!("F{i}")).collect(),
        ..DiagramStyle::default()
    };
    let [crown, profile, end, pavilion] =
        render_vector_views(&octahedron(), &config(), &style, &print()).expect("views");
    assert_eq!(crown.caption, "CROWN");
    assert_eq!(profile.caption, "PROFILE");
    assert_eq!(end.caption, "END");
    assert_eq!(pavilion.caption, "PAVILION");
    for view in [&crown, &pavilion] {
        assert_eq!(count(view, LineWeight::Outline), 4, "{}", view.caption);
        assert_eq!(count(view, LineWeight::Edge), 4, "{}", view.caption);
        assert_eq!(count(view, LineWeight::Tick), 96, "{}", view.caption);
        // Every label fits inside its face, so no face needs a leader.
        assert_eq!(count(view, LineWeight::Leader), 0, "{}", view.caption);
        // Twelve tooth numbers on a 96 gear, the top one written as 96.
        assert!(view.labels.iter().any(|label| label.text == "96"));
        assert!(!view.labels.iter().any(|label| label.text == "0"));
    }
    // From the side the four faces toward +Z meet at the front vertex.
    for view in [&profile, &end] {
        assert_eq!(count(view, LineWeight::Outline), 4, "{}", view.caption);
        assert_eq!(count(view, LineWeight::Edge), 4, "{}", view.caption);
        assert_eq!(count(view, LineWeight::Tick), 0, "{}", view.caption);
    }
    // Each upper face is labelled once on the crown view.
    let facet_labels = crown
        .labels
        .iter()
        .filter(|label| label.text.starts_with('F'))
        .count();
    assert_eq!(facet_labels, 4);
}

/// A zero-sized frame (either side), an empty mesh or a scale that is not a number of points
/// gives an error.
#[test]
fn nothing_to_draw_gives_no_views() {
    for (width, height) in [(0, 600), (560, 0), (0, 0)] {
        let zero = DiagramConfig {
            width,
            height,
            ..config()
        };
        assert_eq!(
            render_vector_views(&octahedron(), &zero, &DiagramStyle::default(), &print()),
            Err(VectorViewError::NothingToDraw),
            "{width}x{height}"
        );
    }
    assert_eq!(
        render_vector_views(
            &SolidMesh::default(),
            &config(),
            &DiagramStyle::default(),
            &print()
        ),
        Err(VectorViewError::NothingToDraw)
    );
    for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            render_vector_views(
                &octahedron(),
                &config(),
                &DiagramStyle::default(),
                &PrintSettings::new(scale)
            ),
            Err(VectorViewError::BadScale),
            "{scale}"
        );
    }
}

/// A corner repeated a hair off its place (an edge seen end-on) leaves the polygon's inside
/// inside. Without a tolerance, the middle of this polygon would count as outside.
#[test]
fn a_repeated_corner_does_not_empty_a_polygon() {
    let polygon = [
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 10.0),
        (10.000_01, 9.999_98),
        (0.0, 10.0),
    ];
    assert!(inside_convex(&polygon, (5.0, 5.0), 0.06));
    assert!(!inside_convex(&polygon, (11.0, 5.0), 0.06));
    assert!(!inside_convex(&polygon, (5.0, -1.0), 0.06));
}

/// A tiny triangle far from the origin keeps its interior point inside it.
#[test]
fn the_interior_point_of_a_tiny_far_triangle_is_inside_it() {
    let triangle = [(500.0, 500.0), (500.5, 500.0), (500.0, 500.3)];
    let point = interior_of(&triangle).1;
    assert!(inside_convex(&triangle, point, 0.0), "{point:?}");
    assert!((point.0 - (500.0 + 0.5 / 3.0)).abs() < 1e-3, "{point:?}");
    assert!((point.1 - 500.1).abs() < 1e-3, "{point:?}");
}

/// When no spot of a view can hold a label (every label is wider than the view), no label is
/// printed over other text or off the page: each tier is reported in the view's `unlabelled`
/// list instead (a tier that is drawn in a view and labelled in none of the four).
#[test]
fn a_tier_with_no_room_anywhere_is_reported_and_not_printed() {
    let wide_a = "A".repeat(100);
    let wide_b = "B".repeat(100);
    let style = DiagramStyle {
        facet_labels: (0..8)
            .map(|i| {
                if i % 2 == 0 {
                    wide_a.clone()
                } else {
                    wide_b.clone()
                }
            })
            .collect(),
        ..DiagramStyle::default()
    };
    let views = render_vector_views(&octahedron(), &config(), &style, &print()).expect("views");
    for view in &views {
        assert!(
            !view
                .labels
                .iter()
                .any(|label| label.text == wide_a || label.text == wide_b),
            "{}",
            view.caption
        );
        // The side view looks at the four faces toward +Z, the odd ones; every other view shows
        // two faces of each tier.
        let expected = if view.caption == "PROFILE" {
            vec![wide_b.clone()]
        } else {
            vec![wide_a.clone(), wide_b.clone()]
        };
        assert_eq!(view.unlabelled, expected, "{}", view.caption);
    }
}

/// Pentalume's closed mesh, the sheet's labels (each facet's tier code alone, as
/// `render_vector_cut_views` passes them) and the print settings with the tier of every facet.
///
/// The design is "Pentalume Sapphire", read from the design library
/// (`pleochroma_vault::test_designs::TestDesign::Pentalume`); `None` (a skip line is printed)
/// when the library lacks it, and the test returns.
pub(super) fn pentalume() -> Option<(SolidMesh, DiagramStyle, PrintSettings)> {
    pentalume_from(
        pleochroma_vault::test_designs::library_path().as_deref(),
        &mut std::io::stderr(),
    )
}

/// [`pentalume`] from the library at `library`, with the skip line written to `report`.
pub(super) fn pentalume_from(
    library: Option<&std::path::Path>,
    report: &mut dyn std::io::Write,
) -> Option<(SolidMesh, DiagramStyle, PrintSettings)> {
    let text = pleochroma_vault::test_designs::asc_reporting(
        library,
        pleochroma_vault::test_designs::TestDesign::Pentalume,
        report,
    )?;
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("Pentalume parses");
    let design = pleochroma_cut_core::Design::from_asc_schedule(
        pleochroma_cut_core::PreformSpec::block(3.0, 1.0, 3.0),
        &schedule,
    );
    let solved = design.solve().expect("every tier is pinned");
    let SolidStatus::Closed(mesh) = build_solid_mesh(&design.planes_from_solved(&solved)) else {
        panic!("Pentalume closes");
    };
    let map = crate::facet_map::FacetMap::from_design(
        &design,
        &pleochroma_cut_core::AlignedMasts::new(&design, &solved).expect("one mast per tier"),
    );
    let facet_labels = (0..map.facet_count())
        .map(|id| {
            map.facet_label(id)
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    let style = DiagramStyle {
        facet_labels,
        ..DiagramStyle::default()
    };
    let print = PrintSettings {
        facet_tiers: (0..map.facet_count()).map(|id| map.tier_of(id)).collect(),
        ..print()
    };
    Some((mesh, style, print))
}

/// The sheet's frame for Pentalume's 80-tooth gear.
pub(super) fn pentalume_config() -> DiagramConfig {
    DiagramConfig {
        gear_teeth: 80,
        symmetry_order: 5,
        ..config()
    }
}

/// One view as [`render_vector_views`] draws it, with what went into it.
pub(super) struct Traced {
    /// The drawing.
    pub(super) view: VectorView,
    /// Its leader labels, each with its facet.
    pub(super) leaders: Vec<LeaderLabel>,
    /// The pieces it draws.
    pub(super) pieces: Vec<Piece>,
    /// Its layout.
    pub(super) layout: PanelLayout,
}

/// The four views of `mesh`, in the order of [`render_vector_views`].
pub(super) fn traced_views(
    mesh: &SolidMesh,
    config: &DiagramConfig,
    style: &DiagramStyle,
    print: &PrintSettings,
) -> Vec<Traced> {
    let inputs = Inputs::new(config, style, print).expect("the font opens");
    let turned = turned_quarter(mesh);
    [
        (mesh, PanelKind::Crown, "CROWN"),
        (mesh, PanelKind::Profile, "PROFILE"),
        (&turned, PanelKind::Profile, "END"),
        (mesh, PanelKind::Pavilion, "PAVILION"),
    ]
    .into_iter()
    .map(|(drawn, kind, caption)| {
        let drawn_view = draw_view(drawn, &inputs, kind, caption).expect("the view is finite");
        let layout = compute_single_panel_layout(
            drawn,
            config.width,
            config.height,
            kind,
            crate::diagram2d::tests::text_metrics(),
        );
        let pieces = facing_pieces(drawn, &layout, style, Turn::None);
        Traced {
            view: drawn_view.view,
            leaders: drawn_view.leaders,
            pieces,
            layout,
        }
    })
    .collect()
}

/// The shorter side of the screen box of `points`.
fn box_side(points: &[(f32, f32)]) -> f32 {
    let spread = |axis: fn(&(f32, f32)) -> f32| {
        let values = points.iter().map(axis);
        let high = values.clone().fold(f32::NEG_INFINITY, f32::max);
        let low = values.fold(f32::INFINITY, f32::min);
        high - low
    };
    spread(|point| point.0).min(spread(|point| point.1))
}

/// The area of the polygon `points` (shoelace).
fn polygon_area(points: &[(f32, f32)]) -> f32 {
    let twice: f32 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.0.mul_add(b.1, -(b.0 * a.1)))
        .sum();
    twice.abs() / 2.0
}

/// The tier code with the smallest total area of drawn pieces in `traced` (the first by name on
/// a tie), or `None` when the view draws no labelled facet.
fn smallest_tier(traced: &Traced, style: &DiagramStyle) -> Option<String> {
    let mut areas: BTreeMap<&str, f32> = BTreeMap::new();
    for piece in &traced.pieces {
        let code = style.facet_labels[piece.facet_id].as_str();
        if !code.is_empty() {
            *areas.entry(code).or_default() += polygon_area(&piece.points);
        }
    }
    areas
        .into_iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(code, _)| code.to_string())
}

/// Every tier with a drawn facet of Pentalume is labelled in each of the four views by the rule
/// of that view, tier by tier: a plan view (crown, pavilion) holds at least one label of the tier
/// and never more than the tier has facets; a side view (profile, end) holds exactly one when
/// some facet of the tier is more than a hairline there, none when every facet is a hairline
/// (that tier is labelled in another view), and never two. No view reports an unlabelled tier,
/// the tier with the smallest facets in the crown view and the one in the pavilion view keep
/// their labels there (the rule labels tiny facets too), and the drawings come out the same
/// twice. Fails when a view drops a tier's label, doubles it in a side view, or labels a
/// hairline.
#[test]
fn every_tier_of_pentalume_is_labelled_in_every_view() {
    let Some((mesh, style, print)) = pentalume() else {
        return;
    };
    let config = pentalume_config();
    let views = render_vector_views(&mesh, &config, &style, &print).expect("views");
    let traced_all = traced_views(&mesh, &config, &style, &print);
    for (traced, view) in traced_all.iter().zip(&views) {
        let mut corners: BTreeMap<usize, Vec<(f32, f32)>> = BTreeMap::new();
        for piece in &traced.pieces {
            corners
                .entry(piece.facet_id)
                .or_default()
                .extend(piece.points.iter().copied());
        }
        // Each tier code with the box side of each of its facets in this view.
        let mut tiers: BTreeMap<&str, Vec<f32>> = BTreeMap::new();
        for (facet, points) in &corners {
            let code = style.facet_labels[*facet].as_str();
            if !code.is_empty() {
                tiers.entry(code).or_default().push(box_side(points));
            }
        }
        assert!(tiers.len() >= 3, "{}: {:?}", view.caption, tiers.keys());
        let plan = traced.layout.kind.has_index_wheel();
        let hairline = view.stroke_width(LineWeight::Edge) * HAIRLINE_EDGE_STROKES;
        for (tier, sides) in &tiers {
            let labels = view
                .labels
                .iter()
                .filter(|label| label.text == *tier)
                .count();
            let widest = sides.iter().copied().fold(0.0, f32::max);
            let at = format!(
                "{} {tier}: {labels} labels, {} facets",
                view.caption,
                sides.len()
            );
            if plan {
                assert!((1..=sides.len()).contains(&labels), "{at}");
            } else if widest > 2.0 * hairline {
                assert_eq!(labels, 1, "{at}");
            } else if widest < 0.5 * hairline {
                assert_eq!(labels, 0, "{at}: a hairline is not labelled");
            } else {
                assert!(labels <= 1, "{at}");
            }
        }
        assert!(
            view.unlabelled.is_empty(),
            "{}: {:?}",
            view.caption,
            view.unlabelled
        );
    }
    // The tiny facets keep their labels where they sit: the tier with the smallest facets seen
    // from above on the crown, the one seen from below on the pavilion.
    let [crown, _, _, pavilion] = &views;
    for (traced, view) in [(&traced_all[0], crown), (&traced_all[3], pavilion)] {
        let tiny = smallest_tier(traced, &style).expect("the view draws labelled tiers");
        assert!(
            view.labels.iter().any(|label| label.text == tiny),
            "{}: the smallest tier {tiny} lost its label",
            view.caption
        );
    }
    for view in &views {
        assert!(view.unlabelled.is_empty(), "{}", view.caption);
    }
    assert_eq!(
        Ok(views.clone()),
        render_vector_views(&mesh, &config, &style, &print)
    );
}

/// A rectangle `(left, top, right, bottom)` as the leader test reads a text box.
type Rect = (f32, f32, f32, f32);

/// The rectangle of `label`: the box of its shaped run.
fn rect_of(label: &VectorLabel) -> Rect {
    let area = TextBox::of_label(label);
    (
        area.centre.0 - area.half.0,
        area.centre.1 - area.half.1,
        area.centre.0 + area.half.0,
        area.centre.1 + area.half.1,
    )
}

/// Whether two rectangles share some area (touching is not sharing).
fn rects_share_area(a: Rect, b: Rect) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Whether the segment `from`-`to` meets `rect`, by the slab method: the part of the segment
/// between the two vertical edges and the part between the two horizontal edges must overlap.
fn segment_meets(from: (f32, f32), to: (f32, f32), rect: Rect) -> bool {
    let (mut near, mut far) = (0.0_f32, 1.0_f32);
    for (start, step, low, high) in [
        (from.0, to.0 - from.0, rect.0, rect.2),
        (from.1, to.1 - from.1, rect.1, rect.3),
    ] {
        if step.abs() < 1e-9 {
            if start < low || start > high {
                return false;
            }
        } else {
            let (at_low, at_high) = ((low - start) / step, (high - start) / step);
            near = near.max(at_low.min(at_high));
            far = far.min(at_low.max(at_high));
            if near > far {
                return false;
            }
        }
    }
    true
}

/// Twice the signed area of the triangle `a`, `b`, `c`.
fn turn(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    (b.0 - a.0).mul_add(c.1 - a.1, -((b.1 - a.1) * (c.0 - a.0)))
}

/// Whether segment `p`-`q` and segment `r`-`s` cross at a point inside both.
fn segments_properly_cross(p: (f32, f32), q: (f32, f32), r: (f32, f32), s: (f32, f32)) -> bool {
    turn(r, s, p) * turn(r, s, q) < 0.0 && turn(p, q, r) * turn(p, q, s) < 0.0
}

/// Pentalume's leader labels stay inside their view and overlap no other text (no label inside a
/// facet, no tooth number, no other leader label, not the caption), and no leader line runs
/// through any text of the view (its own label included: it stops short of it) or crosses another
/// leader. The overlap, segment-box and crossing tests are written here, not the code's own
/// helpers; the boxes are those of the shaped text. Fails when a leader label
/// lands on text or a leader is drawn through one. Returns how many leader labels it checked and
/// how many of them sit in the crown and pavilion views.
pub(super) fn check_leader_labels_keep_clear(
    mesh: &SolidMesh,
    style: &DiagramStyle,
    print: &PrintSettings,
    config: &DiagramConfig,
) -> (usize, usize) {
    let mut leaders_seen = 0;
    // Whether a plan view needs a leader depends on the design (the library version of Pentalume
    // fits every crown label inside its facet), so the floor is over the plan views together.
    let mut plan_leaders = 0;
    for traced in traced_views(mesh, config, style, print) {
        let view = &traced.view;
        if traced.layout.kind.has_index_wheel() {
            plan_leaders += traced.leaders.len();
        }
        let caption = rect_of(&view.caption_label);
        let texts: Vec<(&VectorLabel, Rect)> = view
            .labels
            .iter()
            .map(|label| (label, rect_of(label)))
            .collect();
        for leader in &traced.leaders {
            let own = rect_of(&leader.label);
            assert!(
                own.0 >= 0.0 && own.1 >= 0.0 && own.2 <= view.width && own.3 <= view.height,
                "{}: {:?} leaves the view",
                view.caption,
                leader.label
            );
            assert!(
                !rects_share_area(own, caption),
                "{}: {:?}",
                view.caption,
                leader.label
            );
            // Every text of the view shares area with it, itself excepted: the labels inside
            // facets, the tooth numbers and the other leader labels.
            let sharing = texts
                .iter()
                .filter(|(_, area)| rects_share_area(own, *area))
                .count();
            assert_eq!(sharing, 1, "{}: {:?}", view.caption, leader.label);
            if let Some(line) = leader.line {
                assert!(
                    !segment_meets(line.from, line.to, caption),
                    "{}: the caption",
                    view.caption
                );
                for (label, area) in &texts {
                    assert!(
                        !segment_meets(line.from, line.to, *area),
                        "{}: the {} leader runs through {}",
                        view.caption,
                        leader.label.text,
                        label.text
                    );
                }
            }
            leaders_seen += 1;
        }
        let lines: Vec<VectorLine> = traced
            .leaders
            .iter()
            .filter_map(|leader| leader.line)
            .collect();
        for (index, first) in lines.iter().enumerate() {
            for second in &lines[index + 1..] {
                assert!(
                    !segments_properly_cross(first.from, first.to, second.from, second.to),
                    "{}: {first:?} crosses {second:?}",
                    view.caption
                );
            }
        }
    }
    (leaders_seen, plan_leaders)
}

/// The text rules of the leader labels hold on Pentalume, which has leaders in the plan views and
/// in the side views.
#[test]
fn pentalume_leader_labels_keep_clear_of_all_other_text() {
    let Some((mesh, style, print)) = pentalume() else {
        return;
    };
    let (leaders_seen, plan_leaders) =
        check_leader_labels_keep_clear(&mesh, &style, &print, &pentalume_config());
    assert!(plan_leaders >= 1, "no plan view has a leader");
    assert!(
        leaders_seen >= 4,
        "{leaders_seen} leader labels were checked"
    );
}

/// The same text rules hold on the round brilliant template of `pleochroma-cut-core`, a real
/// design that is always there: its views are drawn and every leader label it gets (the culet's
/// and the girdle's facets are small) keeps clear of all other text.
#[test]
fn the_templates_leader_labels_keep_clear_of_all_other_text() {
    let (mesh, style, print) = template_brilliant();
    let config = template_config();
    let views = render_vector_views(&mesh, &config, &style, &print).expect("views");
    assert!(views.iter().all(|view| !view.labels.is_empty()));
    check_leader_labels_keep_clear(&mesh, &style, &print, &config);
}

/// Every leader of Pentalume starts inside the facet its label names and stops just short of the
/// label; on the crown and pavilion some leader labels sit in the band inside the wheel's ticks.
#[test]
fn pentalume_leaders_run_from_their_facet_to_their_label() {
    let Some((mesh, style, print)) = pentalume() else {
        return;
    };
    let mut band_views = 0;
    for traced in traced_views(&mesh, &pentalume_config(), &style, &print) {
        let view = &traced.view;
        let tolerance = corner_tolerance(view);
        assert_eq!(
            count(view, LineWeight::Leader),
            traced
                .leaders
                .iter()
                .filter(|leader| leader.line.is_some())
                .count(),
            "{}",
            view.caption
        );
        for leader in &traced.leaders {
            assert_eq!(leader.label.text, style.facet_labels[leader.facet_id]);
            let Some(line) = leader.line else {
                continue;
            };
            assert_eq!(line.weight, LineWeight::Leader);
            assert!(view.lines.contains(&line), "{}", view.caption);
            assert!(
                traced
                    .pieces
                    .iter()
                    .any(|piece| piece.facet_id == leader.facet_id
                        && inside_convex(&piece.points, line.from, tolerance)),
                "{}: the {} leader starts outside its facet",
                view.caption,
                leader.label.text
            );
            let end_gap = LEADER_END_GAP_EMS * leader.label.size;
            let short = TextBox::of_label(&leader.label).nearest_distance(line.to);
            assert!(
                short >= end_gap * 0.9 && short <= end_gap * 1.5,
                "{}: the {} leader stops {short} from its label",
                view.caption,
                leader.label.text
            );
        }
        if traced.layout.kind.has_index_wheel() && !traced.leaders.is_empty() {
            let centre = (traced.layout.center_x, traced.layout.center_y);
            let ticks = traced.layout.wheel_radius_px * TICK_INNER;
            assert!(
                traced
                    .leaders
                    .iter()
                    .any(
                        |leader| TextBox::of_label(&leader.label).farthest_distance(centre) < ticks
                    ),
                "{}: no leader label in the band",
                view.caption
            );
            band_views += 1;
        }
    }
    assert!(band_views >= 1, "no plan view has a leader to check");
}

/// The SVG draws the leaders as a path of their own, first and thinnest.
#[test]
fn the_svg_draws_the_leaders_first_and_thinnest() {
    let Some((mesh, style, print)) = pentalume() else {
        return;
    };
    let views = render_vector_views(&mesh, &pentalume_config(), &style, &print).expect("views");
    let pavilion = &views[3];
    let svg = view_to_svg(pavilion);
    assert_eq!(
        svg.matches("<path ").count(),
        4,
        "leader, tick, edge and outline"
    );
    let leader_width = format!(
        "stroke-width=\"{}\"",
        number(pavilion.stroke_width(LineWeight::Leader))
    );
    assert_eq!(leader_width, "stroke-width=\"1.01\"");
    let first_path = &svg[svg.find("<path ").expect("a path")..];
    let first_path = &first_path[..first_path.find("/>").expect("a closed path")];
    assert!(first_path.contains(&leader_width), "{first_path}");
    for weight in [LineWeight::Tick, LineWeight::Edge, LineWeight::Outline] {
        assert!(
            pavilion.stroke_width(LineWeight::Leader) < pavilion.stroke_width(weight),
            "{weight:?}"
        );
    }
}

/// An empty 560 x 600 view at the tests' scale.
pub(super) fn empty_view() -> VectorView {
    let measure = Measurer::new().expect("the font opens").measure("T", 18.0);
    VectorView {
        width: 560.0,
        height: 600.0,
        points_per_unit: TEST_POINTS_PER_UNIT,
        caption: "T".to_string(),
        caption_label: measure.label("T", (280.0, 580.0)),
        lines: Vec::new(),
        labels: Vec::new(),
        unlabelled: Vec::new(),
    }
}

/// A piece of facet `facet_id` with these corners and no seams.
pub(super) fn piece(facet_id: usize, points: Vec<(f32, f32)>) -> Piece {
    Piece {
        facet_id,
        seam: vec![false; points.len()],
        points,
    }
}

/// A square piece of facet `facet_id`, `side` wide, its top left corner at `(x, y)`.
pub(super) fn square(facet_id: usize, x: f32, y: f32, side: f32) -> Piece {
    piece(
        facet_id,
        vec![(x, y), (x + side, y), (x + side, y + side), (x, y + side)],
    )
}

/// The layout of a 560 x 600 view whose stone is centred on `(280, 300)`, with a wheel ring of
/// radius 270.
pub(super) const fn layout_of(kind: PanelKind) -> PanelLayout {
    PanelLayout {
        kind,
        center_x: 280.0,
        center_y: 300.0,
        scale: 1.0,
        wheel_radius_px: 270.0,
        clip: (0, 0, 559, 599),
        caption: (0, 0, 559, 0),
    }
}

/// A style that labels facet `i` with `labels[i]`.
pub(super) fn style_of(labels: &[&str]) -> DiagramStyle {
    DiagramStyle {
        facet_labels: labels.iter().map(|&label| label.to_string()).collect(),
        ..DiagramStyle::default()
    }
}

/// `pieces` drawn under `layout` in a view of `config`'s size, with `style` and `print`.
pub(super) fn draw_pieces(
    pieces: &[Piece],
    layout: &PanelLayout,
    config: &DiagramConfig,
    style: &DiagramStyle,
    print: &PrintSettings,
) -> Result<Drawn, VectorViewError> {
    let inputs = Inputs::new(config, style, print).expect("the font opens");
    assemble(&inputs, layout, pieces, "T")
}

/// Print settings at the tests' scale with these facet tiers.
pub(super) fn print_with_tiers(tiers: &[usize]) -> PrintSettings {
    PrintSettings {
        facet_tiers: tiers.iter().map(|&tier| Some(tier)).collect(),
        ..print()
    }
}
