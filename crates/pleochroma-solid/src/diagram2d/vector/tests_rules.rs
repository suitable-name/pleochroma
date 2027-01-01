//! The orientation and the size rules of the printed views that no other test file pins: which
//! way each view looks, where a tooth stands against its facet, the wheel of other gear sizes,
//! an inside label inside its own facet, and the smaller label of the plan views.

use super::{
    sizes::{Measurer, TextSizes},
    tests::{
        config, count, draw_pieces, layout_of, octahedron, print, square, style_of, traced_views,
    },
    *,
};
use crate::{diagram2d::geometry::TextBox, stroke::round_to_i32};
use std::{collections::BTreeSet, f32::consts::TAU};

/// `value` as an `f32`, rounded to nearest (through `glam`'s own conversion).
fn narrowed(value: f64) -> f32 {
    glam::DVec2::new(value, 0.0).as_vec2().x
}

/// The unit vector along `(dx, dy)`.
fn unit(dx: f32, dy: f32) -> (f32, f32) {
    let length = dx.hypot(dy);
    (dx / length, dy / length)
}

/// Whether `point` lies in the convex `polygon` (either winding), boundary included.
fn inside_polygon(polygon: &[(f32, f32)], point: (f32, f32)) -> bool {
    let sides: Vec<f32> = polygon
        .iter()
        .enumerate()
        .map(|(index, &from)| {
            let to = polygon[(index + 1) % polygon.len()];
            (to.0 - from.0).mul_add(point.1 - from.1, -((to.1 - from.1) * (point.0 - from.0)))
        })
        .collect();
    sides.iter().all(|&side| side >= -1e-3) || sides.iter().all(|&side| side <= 1e-3)
}

/// The label texts of `view` that start with `F` (the facet labels of the octahedron tests).
fn facet_texts(view: &VectorView) -> BTreeSet<String> {
    view.labels
        .iter()
        .filter(|label| label.text.starts_with('F'))
        .map(|label| label.text.clone())
        .collect()
}

/// The octahedron's facet `i` faces `(x, y, z)` signs by the bits of `i`: `x` is 4, `y` is 2,
/// `z` is 1 (a set bit is a plus). The crown looks from `+Y`, the pavilion from `-Y`, the
/// profile from `+Z` and the end view from `-X`: each shows the four facets facing it, and
/// nothing else. Fails when a view looks from the wrong side (the end view from `+X`, say).
#[test]
fn every_view_shows_the_facets_that_face_it() {
    let style = DiagramStyle {
        facet_labels: (0..8).map(|i| format!("F{i}")).collect(),
        ..DiagramStyle::default()
    };
    let views = render_vector_views(&octahedron(), &config(), &style, &print()).expect("views");
    let set =
        |ids: [usize; 4]| -> BTreeSet<String> { ids.iter().map(|i| format!("F{i}")).collect() };
    assert_eq!(
        facet_texts(&views[0]),
        set([2, 3, 6, 7]),
        "crown: y is plus"
    );
    assert_eq!(
        facet_texts(&views[1]),
        set([1, 3, 5, 7]),
        "profile: z is plus"
    );
    assert_eq!(
        facet_texts(&views[2]),
        set([0, 1, 2, 3]),
        "end view: x is minus"
    );
    assert_eq!(
        facet_texts(&views[3]),
        set([0, 1, 4, 5]),
        "pavilion: y is minus"
    );
}

/// With an index offset of 2 teeth on a 96 gear, the crown's facet at world azimuth 45 degrees
/// (`atan2(z, x)`, index 12) stands on the ray of tooth 10, and so for every facet: the picture
/// of the facet and the tick of its tooth are on one ray from the view's centre, toward `+Z` to
/// the right on the crown and to the left on the pavilion (the mirror). The expected directions
/// are computed here from the facets' own corners. Fails when the pavilion is not mirrored, the
/// index offset is dropped or the ticks run the other way round.
#[test]
fn a_facet_and_its_tooth_stand_on_one_ray_mirrored_on_the_pavilion() {
    let mesh = octahedron();
    let config = DiagramConfig {
        gear_index_offset: 2.0,
        ..config()
    };
    let views = traced_views(&mesh, &config, &DiagramStyle::default(), &print());
    let mut checked = 0;
    for (traced, mirror) in [(&views[0], 1.0_f32), (&views[3], -1.0)] {
        let caption = &traced.view.caption;
        let ticks: Vec<&VectorLine> = traced
            .view
            .lines
            .iter()
            .filter(|line| line.weight == LineWeight::Tick)
            .collect();
        assert_eq!(ticks.len(), 96, "{caption}");
        let centre = (traced.layout.center_x, traced.layout.center_y);
        for piece in &traced.pieces {
            let ring = &mesh
                .rings
                .iter()
                .find(|(id, _)| *id == piece.facet_id)
                .expect("the piece's ring")
                .1;
            let (sum_x, sum_z) = ring.iter().fold((0.0_f64, 0.0_f64), |(x, z), corner| {
                (x + corner.x, z + corner.z)
            });
            let azimuth = narrowed(sum_z.atan2(sum_x));
            let want = (mirror * azimuth.sin(), -azimuth.cos());
            let (sum_u, sum_v) = piece
                .points
                .iter()
                .fold((0.0, 0.0), |(u, v), point| (u + point.0, v + point.1));
            let count_f = piece.points.len() as f32;
            let seen = unit(sum_u / count_f - centre.0, sum_v / count_f - centre.1);
            assert!(
                (seen.0 - want.0).abs() < 2e-3 && (seen.1 - want.1).abs() < 2e-3,
                "{caption}: facet {} is seen along {seen:?}, expected {want:?}",
                piece.facet_id
            );
            let tooth = usize::try_from((round_to_i32(azimuth * 96.0 / TAU) - 2).rem_euclid(96))
                .expect("a tooth index");
            let tick = ticks[tooth];
            let middle = (
                tick.from.0.midpoint(tick.to.0),
                tick.from.1.midpoint(tick.to.1),
            );
            let ray = unit(middle.0 - centre.0, middle.1 - centre.1);
            assert!(
                (ray.0 - want.0).abs() < 2e-3 && (ray.1 - want.1).abs() < 2e-3,
                "{caption}: tooth {tooth} is on {ray:?}, its facet {} on {want:?}",
                piece.facet_id
            );
            checked += 1;
        }
    }
    assert_eq!(
        checked, 8,
        "four facets on the crown and four on the pavilion"
    );
}

/// An inside label lies wholly inside a facet of its own tier: all four corners of its box are in
/// that facet's polygon (a point-in-polygon test written here), in every view.
#[test]
fn an_inside_label_lies_wholly_inside_the_facet_of_its_own_tier() {
    let style = DiagramStyle {
        facet_labels: (0..8).map(|i| format!("F{i}")).collect(),
        ..DiagramStyle::default()
    };
    let mut inside = 0;
    for traced in traced_views(&octahedron(), &config(), &style, &print()) {
        for label in &traced.view.labels {
            if !label.text.starts_with('F') || traced.leaders.iter().any(|l| l.label == *label) {
                continue;
            }
            let facets: Vec<&Piece> = traced
                .pieces
                .iter()
                .filter(|piece| style.facet_labels[piece.facet_id] == label.text)
                .collect();
            assert!(
                !facets.is_empty(),
                "{}: no facet of {}",
                traced.view.caption,
                label.text
            );
            let area = TextBox::of_label(label);
            for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let corner = (
                    sx.mul_add(area.half.0, area.centre.0),
                    sy.mul_add(area.half.1, area.centre.1),
                );
                assert!(
                    facets
                        .iter()
                        .any(|piece| inside_polygon(&piece.points, corner)),
                    "{}: {} reaches {corner:?}, outside its facet",
                    traced.view.caption,
                    label.text
                );
            }
            inside += 1;
        }
    }
    assert!(inside >= 8, "{inside} inside labels were checked");
}

/// The wheel of a printed view follows the gear: a tick per tooth up to 240 teeth and every k-th
/// above (720 teeth draw 240 ticks), a number at every 4th tick up to 64 teeth and every 8th
/// above (counting drawn ticks), tooth 0 written as the tooth count, and a gear of zero teeth
/// draws the wheel of one tooth. Fails when the tick count, the rhythm or the tooth-0 number
/// changes.
#[test]
fn the_printed_wheel_follows_the_gear_size() {
    // (teeth, ticks drawn, the numbers are multiples of)
    for (teeth, ticks, step) in [
        (32_u32, 32_usize, 4_u32),
        (64, 64, 4),
        (96, 96, 8),
        (480, 240, 16),
        (720, 240, 24),
    ] {
        let config = DiagramConfig {
            gear_teeth: teeth,
            ..config()
        };
        let views = render_vector_views(&octahedron(), &config, &DiagramStyle::default(), &print())
            .expect("views");
        let every = if teeth <= 64 { 4 } else { 8 };
        let long = ticks.div_ceil(every);
        for view in [&views[0], &views[3]] {
            let at = format!("{teeth} teeth, {}", view.caption);
            assert_eq!(count(view, LineWeight::Tick), ticks, "{at}");
            let numbers: Vec<u32> = view
                .labels
                .iter()
                .map(|label| label.text.parse().expect("a tooth number"))
                .collect();
            assert!(
                numbers.contains(&teeth),
                "{at}: tooth 0 is written as {teeth}"
            );
            assert!(
                numbers.iter().all(|n| n.is_multiple_of(step)),
                "{at}: {numbers:?}"
            );
            assert!(
                numbers.len() <= long && numbers.len() >= long / 2,
                "{at}: {numbers:?}"
            );
        }
    }
    let config = DiagramConfig {
        gear_teeth: 0,
        ..config()
    };
    let views = render_vector_views(&octahedron(), &config, &DiagramStyle::default(), &print())
        .expect("views");
    for view in [&views[0], &views[3]] {
        assert_eq!(count(view, LineWeight::Tick), 1, "{}", view.caption);
        let texts: Vec<&str> = view
            .labels
            .iter()
            .map(|label| label.text.as_str())
            .collect();
        assert_eq!(
            texts,
            ["1"],
            "{}: the one tooth is written as the tooth count",
            view.caption
        );
    }
}

/// A plan view tries a label at the full size and then smaller; a side view never shrinks one.
/// A facet taller than the shrunk label and shorter than the full one holds it inside on the
/// crown, at the shrunk size, and gets a leader label on the profile. Fails when the crown stops
/// shrinking or the profile starts to.
#[test]
fn a_plan_view_shrinks_a_label_to_fit_and_a_side_view_does_not() {
    let sizes = TextSizes::new(560.0, 600.0, 0.5);
    assert!(sizes.shrunk < sizes.full);
    let mut measurer = Measurer::new().expect("the font opens");
    let mut half_height = |size: f32| measurer.measure("A", size).half.1;
    // The mean of the two box heights: above the shrunk label's, below the full one's.
    let side = half_height(sizes.full) + half_height(sizes.shrunk);
    let pieces = [square(0, 200.0, 200.0, side)];
    let style = style_of(&["A"]);
    let run =
        |kind| draw_pieces(&pieces, &layout_of(kind), &config(), &style, &print()).expect("finite");
    let crown = run(PanelKind::Crown);
    assert_eq!(crown.leaders.len(), 0, "the shrunk label fits inside");
    let label = crown
        .view
        .labels
        .iter()
        .find(|l| l.text == "A")
        .expect("the label");
    assert!(
        (label.size - sizes.shrunk).abs() < 1e-4,
        "{label:?}, shrunk {}",
        sizes.shrunk
    );

    let profile = run(PanelKind::Profile);
    assert_eq!(
        profile.leaders.len(),
        1,
        "the full size does not fit and is not shrunk"
    );
    let label = profile
        .view
        .labels
        .iter()
        .find(|l| l.text == "A")
        .expect("the label");
    let on_the_facet =
        (200.0..=200.0 + side).contains(&label.x) && (200.0..=200.0 + side).contains(&label.y);
    assert!(!on_the_facet, "{label:?} sits on the facet");
}
