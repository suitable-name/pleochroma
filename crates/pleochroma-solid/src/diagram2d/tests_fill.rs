//! The drawing primitives of the diagram: the scanline fill (its coverage, depth rule, clip,
//! hatch and selected blend), the depth-tested edge, the meet marker and the order of the
//! outline passes.

use super::{
    DiagramConfig, DiagramFrame, DiagramStyle, HATCH_PERIOD,
    fill::{draw_edge, draw_meet_marker, fill_polygon},
    render_diagram,
};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh};

/// The clip that is the whole 32 x 32 test frame.
const WHOLE: (i32, i32, i32, i32) = (0, 0, 31, 31);
/// The edge color of the tests, which no fill uses.
const MAGENTA: [u8; 3] = [255, 0, 255];
/// The depth slack of the marker tests.
const SLACK: f32 = 0.01;
/// The base color of the fills.
const BASE: [u8; 3] = [200, 205, 215];

/// A blank 32 x 32 frame.
fn blank() -> DiagramFrame {
    DiagramFrame::blank(32, 32, DiagramStyle::default().background)
}

/// The color of pixel `(x, y)`.
fn rgb(frame: &DiagramFrame, x: i32, y: i32) -> [u8; 3] {
    let idx = frame.idx(x, y).expect("inside the frame") * 4;
    [frame.color[idx], frame.color[idx + 1], frame.color[idx + 2]]
}

/// The pick value (`facet id + 1`) of pixel `(x, y)`.
fn pick(frame: &DiagramFrame, x: i32, y: i32) -> u32 {
    frame.pick[frame.idx(x, y).expect("inside the frame")]
}

/// The corners of the axis-aligned square `(x0, y0)` to `(x1, y1)`, all at `depth`.
const fn square(x0: f32, y0: f32, x1: f32, y1: f32, depth: f32) -> [(f32, f32, f32); 4] {
    [
        (x0, y0, depth),
        (x1, y0, depth),
        (x1, y1, depth),
        (x0, y1, depth),
    ]
}

/// Every pixel of the frame that carries a facet.
fn painted(frame: &DiagramFrame) -> Vec<(i32, i32)> {
    let mut found = Vec::new();
    for y in 0..32 {
        for x in 0..32 {
            if pick(frame, x, y) != 0 {
                found.push((x, y));
            }
        }
    }
    found
}

/// How many pixels of `frame` are exactly `rgb`.
fn pixels_of_color(frame: &DiagramFrame, color: [u8; 3]) -> usize {
    let (pixels, _remainder) = frame.color.as_chunks::<4>();
    pixels.iter().filter(|px| px[..3] == color).count()
}

/// The frame a fill leaves: a surface at depth 0 over rows 0 to 30 and every column.
fn surface() -> DiagramFrame {
    let mut frame = blank();
    fill_polygon(
        &mut frame,
        &square(0.0, 0.0, 31.0, 31.0, 0.0),
        0,
        BASE,
        &DiagramStyle::default(),
        WHOLE,
    );
    frame
}

/// A pixel belongs to a polygon when its centre, the integer coordinate, lies inside it: on
/// integer corners every pixel of the closed square is covered and none outside it; between
/// integers only the centres inside. Fails when the fill drops a pixel the polygon holds, paints
/// one outside it, or shifts the pixel centre by half a pixel.
#[test]
fn a_fill_paints_the_pixels_whose_centres_lie_inside_the_polygon() {
    let style = DiagramStyle::default();
    let mut frame = blank();
    fill_polygon(
        &mut frame,
        &square(10.0, 10.0, 20.0, 20.0, 0.0),
        0,
        BASE,
        &style,
        WHOLE,
    );
    let covered = painted(&frame);
    // Half-open on both axes: a centre on the far edge belongs to the next shape.
    assert_eq!(covered.len(), 100, "x 10..=19 and y 10..=19");
    for y in 10..20 {
        for x in 10..20 {
            assert!(
                covered.contains(&(x, y)),
                "({x}, {y}) is inside the square, not painted"
            );
        }
    }

    let mut frame = blank();
    fill_polygon(
        &mut frame,
        &square(10.5, 10.5, 19.5, 19.5, 0.0),
        0,
        BASE,
        &style,
        WHOLE,
    );
    let covered = painted(&frame);
    assert_eq!(covered.len(), 81, "the centres 11 to 19 on both axes");
    assert!(
        covered
            .iter()
            .all(|&(x, y)| (11..=19).contains(&x) && (11..=19).contains(&y)),
        "{covered:?}"
    );
}

/// Two squares that share the edge `x = 15` (a pixel centre) fill every pixel exactly once: each
/// filled alone, their pick masks are disjoint and their union is the whole 10..20 square without
/// a gap, whatever the drawing order. Fails on a closed x span, where column 15 is in both.
#[test]
fn adjacent_polygons_fill_every_pixel_exactly_once() {
    let style = DiagramStyle::default();
    let alone = |x0: f32, x1: f32| {
        let mut frame = blank();
        fill_polygon(
            &mut frame,
            &square(x0, 10.0, x1, 20.0, 0.0),
            0,
            BASE,
            &style,
            WHOLE,
        );
        painted(&frame)
    };
    let (left, right) = (alone(10.0, 15.0), alone(15.0, 20.0));
    assert!(
        left.iter().all(|pixel| !right.contains(pixel)),
        "a pixel is filled twice"
    );
    let mut union: Vec<(i32, i32)> = left.iter().chain(&right).copied().collect();
    union.sort_unstable();
    let mut whole = alone(10.0, 20.0);
    whole.sort_unstable();
    assert_eq!(union, whole, "the union is the whole square, without a gap");
    assert!(left.contains(&(14, 15)) && !left.contains(&(15, 15)));
    assert!(right.contains(&(15, 15)) && !right.contains(&(20, 15)));
}

/// The nearer polygon wins a pixel whatever the drawing order, an equal depth does not
/// overwrite, and pixels no polygon covers stay background.
#[test]
fn the_nearer_polygon_wins_a_pixel() {
    let style = DiagramStyle::default();
    let mut frame = blank();
    fill_polygon(
        &mut frame,
        &square(8.0, 8.0, 20.0, 20.0, 1.0),
        0,
        BASE,
        &style,
        WHOLE,
    );
    fill_polygon(
        &mut frame,
        &square(14.0, 14.0, 26.0, 26.0, 0.5),
        1,
        BASE,
        &style,
        WHOLE,
    );
    fill_polygon(
        &mut frame,
        &square(12.0, 12.0, 24.0, 24.0, 0.5),
        2,
        BASE,
        &style,
        WHOLE,
    );
    assert_eq!(pick(&frame, 10, 10), 1, "only the first covers it");
    assert_eq!(
        pick(&frame, 13, 13),
        3,
        "the third is nearer than the first"
    );
    assert_eq!(
        pick(&frame, 16, 16),
        2,
        "the third ties the second and does not overwrite"
    );
    assert_eq!(pick(&frame, 25, 25), 2);
    assert_eq!(pick(&frame, 30, 30), 0, "background");
}

/// A fill stays inside its clip, also a clip that reaches past the frame.
#[test]
fn a_fill_stays_inside_its_clip() {
    let style = DiagramStyle::default();
    let mut narrow = blank();
    fill_polygon(
        &mut narrow,
        &square(10.0, 10.0, 20.0, 20.0, 0.0),
        0,
        BASE,
        &style,
        (0, 0, 14, 31),
    );
    let covered = painted(&narrow);
    assert!(covered.iter().all(|&(x, _)| x <= 14), "{covered:?}");
    assert_ne!(pick(&narrow, 14, 12), 0);
    assert_eq!(pick(&narrow, 15, 12), 0);

    let mut wide = blank();
    fill_polygon(
        &mut wide,
        &square(10.0, 10.0, 20.0, 20.0, 0.0),
        0,
        BASE,
        &style,
        (-5, -5, 100, 100),
    );
    let mut exact = blank();
    fill_polygon(
        &mut exact,
        &square(10.0, 10.0, 20.0, 20.0, 0.0),
        0,
        BASE,
        &style,
        WHOLE,
    );
    assert_eq!(wide.color, exact.color);
    assert_eq!(wide.pick, exact.pick);
}

/// A flagged facet is hatched in diagonal stripes of `HATCH_PERIOD` px: a pixel is the hatch
/// color where `(x + y) mod 2 period < period`, the facet's own color elsewhere; an unflagged
/// facet has no stripe.
#[test]
fn a_flagged_facet_is_hatched_in_diagonal_stripes_and_an_unflagged_one_is_not() {
    let style = DiagramStyle {
        flagged: vec![true, false],
        ..DiagramStyle::default()
    };
    let mut frame = blank();
    fill_polygon(
        &mut frame,
        &square(2.0, 2.0, 14.0, 14.0, 0.0),
        0,
        BASE,
        &style,
        WHOLE,
    );
    fill_polygon(
        &mut frame,
        &square(18.0, 2.0, 30.0, 14.0, 0.0),
        1,
        BASE,
        &style,
        WHOLE,
    );
    let (mut hatched, mut plain) = (0, 0);
    for (x, y) in painted(&frame) {
        let color = rgb(&frame, x, y);
        if pick(&frame, x, y) == 1 {
            let stripe = (x + y).rem_euclid(HATCH_PERIOD * 2) < HATCH_PERIOD;
            assert_eq!(
                color,
                if stripe { style.hatch_color } else { BASE },
                "({x}, {y})"
            );
            hatched += usize::from(stripe);
            plain += usize::from(!stripe);
        } else {
            assert_eq!(color, BASE, "unflagged ({x}, {y})");
        }
    }
    assert!(
        hatched > 20 && plain > 20,
        "both stripes occur: {hatched} / {plain}"
    );
}

/// A selected facet is filled 58 percent of the way from its color to the selection color:
/// `200, 100, 40` toward `59, 130, 246` is `118, 117, 159` (to a unit), the same on every pixel.
#[test]
fn a_selected_facet_is_blended_58_percent_toward_the_selection_color() {
    let style = DiagramStyle {
        selected: vec![true],
        ..DiagramStyle::default()
    };
    assert_eq!(style.selected_color, [59, 130, 246]);
    let mut frame = blank();
    fill_polygon(
        &mut frame,
        &square(4.0, 4.0, 28.0, 28.0, 0.0),
        0,
        [200, 100, 40],
        &style,
        WHOLE,
    );
    let covered = painted(&frame);
    assert!(covered.len() > 400);
    for (x, y) in covered {
        let color = rgb(&frame, x, y);
        for (channel, expected) in [118_u8, 117, 159].into_iter().enumerate() {
            assert!(
                color[channel].abs_diff(expected) <= 1,
                "({x}, {y}) channel {channel}: {} instead of {expected}",
                color[channel]
            );
        }
    }
}

/// The depth slack an edge pixel has follows its facet's plane, not the size of the design:
/// 1.5 depth steps of the plane per pixel plus 1e-4 of the magnitude it is evaluated from.
/// Against a surface at depth 0 a flat facet that lies 0.01 behind is hidden (it has next to
/// no slack), a steep one (a step of 1 per pixel) that lies 0.9 behind is shown and one that lies
/// 2.1 behind is hidden; in front or level always shows; on an empty frame it always paints.
/// Fails with an absolute slack (the old 0.05 showed the flat one and hid the steep one).
#[test]
fn an_edge_is_hidden_only_when_it_lies_more_than_the_slack_of_its_facet_behind_the_surface() {
    for (plane, shown, what) in [
        ((0.0, 0.0, -1.0), true, "in front"),
        ((0.0, 0.0, 0.0), true, "level"),
        ((0.0, 0.0, 0.01), false, "flat, 0.01 behind"),
        ((0.0, 0.0, 1.0), false, "flat, 1 behind"),
        ((1.0, 0.0, -15.1), true, "steep, 0.9 behind"),
        ((1.0, 0.0, -13.9), false, "steep, 2.1 behind"),
    ] {
        let mut frame = surface();
        draw_edge(
            &mut frame,
            (4.0, 8.0),
            (28.0, 8.0),
            plane,
            MAGENTA,
            WHOLE,
            1,
        );
        assert_eq!(rgb(&frame, 16, 8) == MAGENTA, shown, "{what}");
    }
    let mut empty = blank();
    draw_edge(
        &mut empty,
        (4.0, 8.0),
        (28.0, 8.0),
        (0.0, 0.0, 1000.0),
        MAGENTA,
        WHOLE,
        1,
    );
    assert_eq!(rgb(&empty, 16, 8), MAGENTA);
}

/// A stone whose facets are all at 45 degrees (a square bipyramid) with every plane at
/// distance `scale`: its depth changes by one panel unit per unit of the picture.
fn bipyramid(scale: f64) -> SolidMesh {
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let mut planes = Vec::new();
    for sign in [1.0, -1.0] {
        planes.push((DVec3::new(h, sign * h, 0.0), scale));
        planes.push((DVec3::new(-h, sign * h, 0.0), scale));
        planes.push((DVec3::new(0.0, sign * h, h), scale));
        planes.push((DVec3::new(0.0, sign * h, -h), scale));
    }
    match build_solid_mesh(&planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("bipyramid fixture must close: {other:?}"),
    }
}

/// The diagram of a stone with 45 degree facets is the same picture at a scale of 1, 16 and
/// 1/64 (powers of two: the panels fit the stone, so everything but the world-unit depth is
/// the same to the last bit), edges included, and it has edges to compare.
///
/// Fails with an absolute depth bias on the edges (the old `EDGE_DEPTH_BIAS`): the large stone
/// then shows dotted edges, the small one the edges of the hidden facets of the profile panel.
#[test]
fn the_diagram_of_a_stone_with_45_degree_facets_is_the_same_at_every_scale() {
    let config = DiagramConfig {
        width: 300,
        height: 120,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    };
    let style = DiagramStyle::default();
    let frames: Vec<DiagramFrame> = [1.0_f64, 16.0, 1.0 / 64.0]
        .into_iter()
        .map(|scale| render_diagram(&bipyramid(scale), &config, &style))
        .collect();
    let edges = pixels_of_color(&frames[0], style.edge_color);
    assert!(edges > 100, "the reference diagram has {edges} edge pixels");
    assert_eq!(
        frames[1].color(),
        frames[0].color(),
        "the stone 16 times larger"
    );
    assert_eq!(
        frames[2].color(),
        frames[0].color(),
        "the stone 64 times smaller"
    );
    assert_eq!(frames[1].pick(), frames[0].pick());
    assert_eq!(frames[2].pick(), frames[0].pick());
}

/// A far quad behind a near one shows no edge pixel inside the near quad, at the depth of a
/// stone `0.02` times the size of the unit one as at the unit size: the slack follows the
/// quad's own plane, never a fixed world distance. The far quad's own edges are checked
/// against the near quad's fill, and a near quad's edge is drawn as a control.
#[test]
fn a_far_quad_behind_a_near_one_shows_no_edge_inside_the_near_quad() {
    let style = DiagramStyle::default();
    for scale in [1.0_f32, 0.02] {
        let mut frame = blank();
        // The far quad lies wholly inside the near one's outline, 0.2 of the scale behind it.
        let far = square(6.0, 6.0, 26.0, 26.0, 0.4 * scale);
        let near = square(2.0, 2.0, 30.0, 30.0, 0.2 * scale);
        let far_plane = fill_polygon(&mut frame, &far, 0, BASE, &style, WHOLE)
            .expect("the far quad has an area");
        let near_plane = fill_polygon(&mut frame, &near, 1, BASE, &style, WHOLE)
            .expect("the near quad has an area");
        for corner in 0..4 {
            let (from, to) = (far[corner], far[(corner + 1) % 4]);
            draw_edge(
                &mut frame,
                (from.0, from.1),
                (to.0, to.1),
                far_plane,
                MAGENTA,
                WHOLE,
                1,
            );
        }
        assert_eq!(
            pixels_of_color(&frame, MAGENTA),
            0,
            "scale {scale}: an edge of the far quad shows through the near one"
        );
        let (from, to) = (near[0], near[1]);
        draw_edge(
            &mut frame,
            (from.0, from.1),
            (to.0, to.1),
            near_plane,
            MAGENTA,
            WHOLE,
            1,
        );
        assert!(
            pixels_of_color(&frame, MAGENTA) > 20,
            "scale {scale}: the near quad's own edge is drawn"
        );
    }
}

/// The brush grows with the width, and a segment far outside the clip paints only inside it,
/// cheaply and without overflow.
#[test]
fn an_edge_has_the_width_asked_for_and_stays_inside_its_clip() {
    let count = |width: i32| {
        let mut frame = blank();
        draw_edge(
            &mut frame,
            (4.0, 16.0),
            (28.0, 16.0),
            (0.0, 0.0, 0.0),
            MAGENTA,
            WHOLE,
            width,
        );
        pixels_of_color(&frame, MAGENTA)
    };
    let (one, two, three) = (count(1), count(2), count(3));
    assert!((22..=26).contains(&one), "a one pixel line of 24 px: {one}");
    assert!(two > one && three > two, "{one} / {two} / {three}");
    assert!(three <= one * 3 + 12, "{one} / {three}");

    let mut frame = blank();
    draw_edge(
        &mut frame,
        (-1.0e9, 8.0),
        (1.0e9, 8.0),
        (0.0, 0.0, 0.0),
        MAGENTA,
        (8, 0, 15, 31),
        1,
    );
    for y in 0..32 {
        for x in 0..32 {
            let drawn = rgb(&frame, x, y) == MAGENTA;
            if y != 8 || !(8..=15).contains(&x) {
                assert!(!drawn, "({x}, {y}) is outside the clip or the line");
            } else if (9..=14).contains(&x) {
                assert!(drawn, "({x}, {y}) is on the line inside the clip");
            }
        }
    }
}

/// A meet marker is a diamond of 13 pixels about the rounded point, depth-tested like an edge:
/// shown on an empty frame or in front of the surface, hidden behind it.
#[test]
fn a_meet_marker_is_a_diamond_and_hides_behind_the_surface() {
    let white = [250, 250, 250];
    let mut frame = blank();
    draw_meet_marker(&mut frame, (16.2, 15.8, 0.0), SLACK, white, WHOLE);
    assert_eq!(pixels_of_color(&frame, white), 13);
    for (x, y) in [
        (16, 16),
        (18, 16),
        (14, 16),
        (16, 14),
        (16, 18),
        (17, 17),
        (15, 15),
    ] {
        assert_eq!(rgb(&frame, x, y), white, "({x}, {y}) is on the diamond");
    }
    for (x, y) in [(18, 17), (18, 18), (14, 14), (19, 16)] {
        assert_ne!(rgb(&frame, x, y), white, "({x}, {y}) is off the diamond");
    }

    let mut behind = surface();
    draw_meet_marker(&mut behind, (16.0, 16.0, 1.0), SLACK, white, WHOLE);
    assert_eq!(pixels_of_color(&behind, white), 0);
    let mut front = surface();
    draw_meet_marker(&mut front, (16.0, 16.0, 0.0), SLACK, white, WHOLE);
    assert_eq!(pixels_of_color(&front, white), 13);
}

/// The closed box of the pass test: facet 2 is the crown (`+Y`).
fn box_mesh() -> SolidMesh {
    match build_solid_mesh(&[
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("box fixture must close: {other:?}"),
    }
}

/// The outline passes, lowest first: hovered, moved, multi-selected, selected tier, selected
/// facet, provisional. A facet marked up to some pass shows that pass's color on its
/// edges and none of the lower ones. Fails when two passes swap places or a lower pass shows
/// through a higher one.
#[test]
fn the_highest_outline_pass_wins_the_edges_of_a_facet() {
    type Mark = fn(&mut DiagramStyle);
    let marks: [(&str, Mark); 6] = [
        ("hovered", |s| s.hovered = Some(2)),
        ("moved", |s| s.moved = vec![2]),
        ("multi-selected", |s| s.multi_selected = vec![2]),
        ("selected tier", |s| {
            s.selected = vec![false, false, true, false, false, false];
        }),
        ("selected facet", |s| s.selected_facet = Some(2)),
        ("provisional", |s| s.provisional = vec![2]),
    ];
    let config = DiagramConfig {
        width: 300,
        height: 120,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    };
    let mesh = box_mesh();
    for top in 0..marks.len() {
        let mut style = DiagramStyle::default();
        for (_, apply) in &marks[..=top] {
            apply(&mut style);
        }
        let palette = [
            style.hover_color,
            style.moved_color,
            style.multi_selected_color,
            style.selected_color,
            style.selected_facet_color,
            style.provisional_color,
        ];
        let frame = render_diagram(&mesh, &config, &style);
        for (rank, color) in palette.into_iter().enumerate() {
            let shown = pixels_of_color(&frame, color);
            if rank == top {
                assert!(
                    shown > 0,
                    "marked up to {}: its color is missing",
                    marks[top].0
                );
            } else {
                assert_eq!(
                    shown, 0,
                    "marked up to {}: the color of {} shows",
                    marks[top].0, marks[rank].0
                );
            }
        }
    }
}
