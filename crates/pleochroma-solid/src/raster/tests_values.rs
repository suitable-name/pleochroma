//! The values and small rules of the Solid raster, unit by unit: shade,
//! `blend_toward`, the edge depth slack, the span fill's coverage and analytic depth, and
//! `simplify_ring`. The expected numbers are worked out in each test's comment.

use super::{
    edge::edge_depth_passes,
    shading::{blend_toward, shade},
    tests::two_quads_camera,
    tests_exact::no_marker,
    tests_fixes::{render_square, single_ring_mesh},
    *,
};
use glam::{DVec3, Vec3};
use pleochroma::optics::raytracer::Camera;

/// A world point three units ahead of the camera along `-Z`, so that the view direction of
/// the shade is exactly `+Z` for the camera at `(0, 0, d)`.
fn point_in_front_of(camera: &Camera) -> Vec3 {
    camera.origin + Vec3::new(0.0, 0.0, -3.0)
}

/// The Lambert-plus-rim shade of a facet turned to `normal` under `light`, seen along `+Z`,
/// with the default style's `ambient 0.25`, `diffuse 0.75`, `rim 0.18`.
fn shade_of(normal: Vec3, light: Vec3) -> [u8; 3] {
    let camera = Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let style = SolidStyle {
        key_light_dir: light,
        ..SolidStyle::default()
    };
    shade(
        normal,
        point_in_front_of(&camera),
        &camera,
        &style,
        [200, 205, 215],
    )
}

/// The shade is `ambient + diffuse * N.L + rim * (1 - N.V)^2`, clamped, times the base.
///
/// The intensity is clamped to `0..=1`, applied to each base channel and rounded. Worked out
/// for the base `[200, 205, 215]`: facing the light, intensity 1 gives the base;
/// light at 90 degrees leaves the ambient 0.25 (`50, 51.25, 53.75`); a normal tilted by 45
/// degrees (`N.L = N.V = 0.70711`) gives `0.25 + 0.75 * 0.70711 + 0.18 * 0.29289^2 = 0.79577`
/// (`159.15, 163.13, 171.09`); a facet turned away from both light and eye keeps ambient plus
/// the full rim `0.25 + 0.18 = 0.43` (`86, 88.15, 92.45`). Fails when a term, its clamp or the
/// rounding changes.
#[test]
fn shade_follows_ambient_diffuse_and_rim() {
    assert_eq!(shade_of(Vec3::Z, Vec3::Z), [200, 205, 215]);
    assert_eq!(shade_of(Vec3::Z, Vec3::X), [50, 51, 54]);
    assert_eq!(shade_of(Vec3::new(1.0, 0.0, 1.0), Vec3::Z), [159, 163, 171]);
    assert_eq!(shade_of(Vec3::NEG_Z, Vec3::Z), [86, 88, 92]);

    // The intensity is clamped to 1 and the base channel scales linearly below it.
    let camera = Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let bright = SolidStyle {
        ambient: 0.9,
        diffuse: 0.9,
        key_light_dir: Vec3::Z,
        ..SolidStyle::default()
    };
    let point = point_in_front_of(&camera);
    assert_eq!(
        shade(Vec3::Z, point, &camera, &bright, [10, 20, 30]),
        [10, 20, 30]
    );
    let half = SolidStyle {
        ambient: 0.5,
        diffuse: 0.0,
        rim_strength: 0.0,
        ..SolidStyle::default()
    };
    assert_eq!(
        shade(Vec3::Z, point, &camera, &half, [10, 20, 30]),
        [5, 10, 15]
    );
}

/// `blend_toward` is `base + amount * (target - base)` per channel.
///
/// The result is rounded and clamped to a byte. Worked out: `0` is the base and `1` the
/// target; `0.25` between `100` and `200` is `125`; `0.5` between `0` and `255` is `127.5`,
/// which rounds away from zero to `128`; `0.58` from `200` toward `0` is `84`; an amount past
/// the ends is clamped to a byte.
#[test]
fn blend_toward_interpolates_per_channel_and_clamps() {
    let (base, target) = ([0, 100, 200], [255, 0, 100]);
    assert_eq!(blend_toward(base, target, 0.0), base);
    assert_eq!(blend_toward(base, target, 1.0), target);
    assert_eq!(blend_toward(base, target, 0.5), [128, 50, 150]);
    assert_eq!(blend_toward([100; 3], [200; 3], 0.25), [125; 3]);
    assert_eq!(blend_toward([200; 3], [0; 3], 0.58), [84; 3]);
    assert_eq!(blend_toward([200; 3], [250; 3], 2.0), [255; 3]);
    assert_eq!(blend_toward([10; 3], [100; 3], -1.0), [0; 3]);
}

/// The edge depth test admits and refuses an edge pixel, in both directions.
///
/// An edge pixel passes while it is at most `1.5` pixels of depth change plus `1e-4` of its
/// depth behind the buffer; an edge in front of the buffer always passes; a point behind the
/// camera never does. The plane `1/a = 0.2 + 0.01 x` at `x = 0` has depth `5` and a step per
/// pixel of `0.01 * 5^2 = 0.25`, so the slack is `1.5 * 0.25 + 5e-4 = 0.3755`: a buffer `0.3`
/// in front of the edge passes and one `0.4` in front fails. A flat plane has only the
/// relative slack `5e-4`. Fails when the slack is dropped (the edge would vanish behind its own
/// facet's neighbours), grows (back edges show through the front) or changes direction.
#[test]
fn the_edge_depth_slack_admits_and_refuses_in_both_directions() {
    let sloped = (0.01, 0.0, 0.2);
    assert!(
        edge_depth_passes(sloped, 0, 0, 5.0),
        "level with the buffer"
    );
    assert!(
        edge_depth_passes(sloped, 0, 0, 4.7),
        "0.3 behind: inside the slack"
    );
    assert!(
        !edge_depth_passes(sloped, 0, 0, 4.6),
        "0.4 behind: outside the slack"
    );
    assert!(
        edge_depth_passes(sloped, 0, 0, 100.0),
        "in front of the buffer"
    );
    assert!(
        edge_depth_passes(sloped, 0, 0, f32::INFINITY),
        "nothing buffered"
    );
    let flat = (0.0, 0.0, 0.2);
    assert!(
        edge_depth_passes(flat, 7, 9, 4.9996),
        "inside the relative slack 5e-4"
    );
    assert!(
        !edge_depth_passes(flat, 7, 9, 4.999),
        "outside the relative slack"
    );
    assert!(
        !edge_depth_passes((0.0, 0.0, -1.0), 0, 0, 100.0),
        "behind the camera"
    );
}

/// The pick buffer of one polygon alone in a fresh `24 x 18` frame (facet 0, tag 1).
fn polygon_pick(verts: &[(f32, f32, f32)]) -> Vec<u32> {
    let mut raster = SolidRasterizer::new(24, 18);
    let plane = raster.fill_convex_polygon(verts, 0, [9, 9, 9], &SolidStyle::default());
    assert!(plane.is_some(), "the polygon has an area");
    raster.pick().to_vec()
}

/// Asserts that `pieces` cover every pixel of `columns x rows` and nothing else.
///
/// Every pixel of the rectangle is covered by exactly one piece.
fn assert_tiled(
    pieces: &[&[(f32, f32, f32)]],
    columns: std::ops::RangeInclusive<usize>,
    rows: std::ops::RangeInclusive<usize>,
) {
    let picks: Vec<Vec<u32>> = pieces.iter().map(|&verts| polygon_pick(verts)).collect();
    for index in 0..24 * 18 {
        let (x, y) = (index % 24, index / 24);
        let covered = picks.iter().filter(|pick| pick[index] != 0).count();
        if columns.contains(&x) && rows.contains(&y) {
            assert_eq!(
                covered, 1,
                "pixel ({x}, {y}) of the rectangle is filled {covered} times"
            );
        } else {
            assert_eq!(covered, 0, "pixel ({x}, {y}) is outside the rectangle");
        }
    }
}

/// Two triangles sharing a diagonal fill every pixel of their rectangle exactly once.
///
/// The rectangle `3.5..20.2 x 2.5..15.7` covers the pixel centres `4..=20 x 3..=15`; no pixel
/// centre lies on the diagonal, so no pixel may be filled twice. Fails when the span fill
/// rounds a span end the wrong way (a gap or a doubled pixel along the diagonal).
#[test]
fn two_triangles_sharing_a_diagonal_fill_every_pixel_exactly_once() {
    let (a, b, c, d) = (
        (3.5, 2.5, 5.0),
        (20.2, 2.5, 5.0),
        (20.2, 15.7, 5.0),
        (3.5, 15.7, 5.0),
    );
    assert_tiled(&[&[a, b, c], &[a, c, d]], 4..=20, 3..=15);
}

/// Two rectangles sharing an edge on a pixel row fill that row once.
///
/// The rule is half-open on `y`, so the row belongs to the lower rectangle only. Fails when the
/// row is dropped (a gap in the picture along every integer facet edge) or drawn by both.
#[test]
fn rectangles_sharing_an_edge_on_a_pixel_row_fill_the_row_once() {
    let upper = [
        (4.5, 2.5, 5.0),
        (16.5, 2.5, 5.0),
        (16.5, 9.0, 5.0),
        (4.5, 9.0, 5.0),
    ];
    let lower = [
        (4.5, 9.0, 5.0),
        (16.5, 9.0, 5.0),
        (16.5, 15.5, 5.0),
        (4.5, 15.5, 5.0),
    ];
    assert_tiled(&[&upper, &lower], 5..=16, 3..=15);
}

/// Two rectangles sharing an edge on a pixel column fill that column exactly once.
///
/// Each rectangle is filled alone in a fresh frame, so a pixel written by both shows in both
/// pick buffers: the span is half-open on `x` like on `y`, and the column at `x = 10` belongs
/// to the right rectangle only. Fails on a closed `x` span (the column is written twice) and
/// on span ends rounded so that the column is dropped.
#[test]
fn rectangles_sharing_an_edge_on_a_pixel_column_fill_it_exactly_once() {
    let left = [
        (4.5, 2.5, 5.0),
        (10.0, 2.5, 5.0),
        (10.0, 9.5, 5.0),
        (4.5, 9.5, 5.0),
    ];
    let right = [
        (10.0, 2.5, 5.0),
        (16.5, 2.5, 5.0),
        (16.5, 9.5, 5.0),
        (10.0, 9.5, 5.0),
    ];
    assert_tiled(&[&left, &right], 5..=16, 3..=9);
    // The column on the shared edge is the right rectangle's alone.
    let (left_pick, right_pick) = (polygon_pick(&left), polygon_pick(&right));
    for y in 3..=9 {
        assert_eq!(
            left_pick[y * 24 + 10],
            0,
            "row {y}: the left rectangle stops before x = 10"
        );
        assert_ne!(
            right_pick[y * 24 + 10],
            0,
            "row {y}: the right rectangle owns x = 10"
        );
    }
}

/// The depth of a slanted facet is the perspective plane, not a linear ramp.
///
/// `1 / a` is affine in screen position, so `a` is a hyperbola in it. The quad has `a = 2`
/// along `y = 2.5` and `a = 4` along `y = 14.5`, so `1 / a` falls by `0.25 / 12` per row:
/// `1 / a = 0.5 - (y - 2.5) / 48`. The row term is one fused multiply-add and the fit a handful
/// of operations, so the relative error is below `32` rounding steps of `f32::EPSILON`. Fails
/// when the depth is interpolated linearly or the plane is mis-fitted.
#[test]
fn the_fill_depth_is_the_perspective_plane_of_the_facet() {
    let verts = [
        (4.5, 2.5, 2.0),
        (20.5, 2.5, 2.0),
        (20.5, 14.5, 4.0),
        (4.5, 14.5, 4.0),
    ];
    let mut raster = SolidRasterizer::new(24, 18);
    assert!(
        raster
            .fill_convex_polygon(&verts, 0, [9, 9, 9], &SolidStyle::default())
            .is_some()
    );
    let tolerance = 32.0 * f64::from(f32::EPSILON);
    let mut filled = 0;
    for (index, &depth) in raster.depth().iter().enumerate() {
        let (x, y) = (index % 24, index / 24);
        if !(5..=20).contains(&x) || !(3..=14).contains(&y) {
            assert!(depth.is_infinite(), "({x}, {y}) is outside the quad");
            continue;
        }
        filled += 1;
        let row = f64::from(u32::try_from(y).expect("small"));
        let expected = 1.0 / (0.5 - (row - 2.5) / 48.0);
        assert!(
            (f64::from(depth) - expected).abs() <= expected * tolerance,
            "({x}, {y}): depth {depth} against {expected}"
        );
    }
    assert_eq!(filled, 16 * 12);
}

/// The unit square, corner by corner, as a ring.
fn square() -> Vec<DVec3> {
    [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        .iter()
        .map(|&(x, y)| DVec3::new(x, y, 0.0))
        .collect()
}

/// `simplify_ring` of `ring` with no edge flags.
fn simplified(ring: &[DVec3]) -> Vec<DVec3> {
    let (mut dedup, mut out) = (Vec::new(), Vec::new());
    simplify_ring(ring, &[], &mut dedup, &mut out);
    out
}

/// `simplify_ring` merges near-duplicate points, inside the ring and across the wrap-around.
///
/// A point within `1e-7` of the ring's extent of its predecessor is merged. The extent is the
/// diagonal `1.414`, so the merge distance is `1.4e-7`; the duplicates sit `1e-9` away. Fails
/// when near-duplicates survive (a zero-length edge that is stroked and breaks the depth
/// plane), when the kept point is not the first of the cluster, or when the wrap-around pair is
/// not merged.
#[test]
fn simplify_ring_merges_near_duplicates_also_across_the_wrap_around() {
    let corners = square();
    let mut inner = corners.clone();
    inner.insert(1, DVec3::new(1e-9, 0.0, 0.0));
    inner.insert(4, DVec3::new(1.0, 1.0 + 1e-9, 0.0));
    assert_eq!(
        simplified(&inner),
        corners,
        "near-duplicates inside the ring"
    );

    let mut wrapped = corners.clone();
    wrapped.push(DVec3::new(1e-9, 1e-9, 0.0));
    assert_eq!(simplified(&wrapped), corners, "a last point near the first");
    let mut exact = corners.clone();
    exact.push(corners[0]);
    assert_eq!(
        simplified(&exact),
        corners,
        "a last point equal to the first"
    );
}

/// `simplify_ring` of a line or of fewer than three points makes no polygon.
///
/// A ring of collinear points has no area; a ring of fewer than three distinct points is
/// returned as it is (deduplicated). Fails when a degenerate ring becomes a fillable polygon,
/// or when a short ring is lost.
#[test]
fn simplify_ring_of_a_line_or_of_fewer_than_three_points_makes_no_polygon() {
    let line: Vec<DVec3> = (0..4).map(|i| DVec3::new(f64::from(i), 0.0, 0.0)).collect();
    assert!(simplified(&line).len() < 3, "a line has no corners");
    assert_eq!(simplified(&[]), Vec::<DVec3>::new());
    let one = DVec3::new(1.0, 2.0, 3.0);
    assert_eq!(simplified(&[one]), vec![one]);
    assert_eq!(
        simplified(&[one, one, one]),
        vec![one],
        "identical points are one"
    );
    let two = [one, DVec3::new(4.0, 5.0, 6.0)];
    assert_eq!(simplified(&two), two.to_vec());

    // The renderer draws nothing for such a ring and does not fail.
    let raster = render_square(
        &single_ring_mesh(&line, Some(vec![true; 4])),
        &two_quads_camera(),
        64,
        &no_marker(),
    );
    assert!(
        raster.pick().iter().all(|&tag| tag == 0),
        "a line paints no facet"
    );
}
