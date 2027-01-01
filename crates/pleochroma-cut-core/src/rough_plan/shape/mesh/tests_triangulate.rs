//! The display of a cut face: which outline a hole joins and which bridges are allowed.

use glam::DVec3;

use super::triangulate::{bridge, home_outline, triangulate};

/// A diamond of half-width `r` around `(x, y)` in the plane `z = 0`, clockwise (a hole) or not.
fn diamond(x: f64, y: f64, r: f64, clockwise: bool) -> Vec<DVec3> {
    let mut ring = vec![
        DVec3::new(x + r, y, 0.0),
        DVec3::new(x, y + r, 0.0),
        DVec3::new(x - r, y, 0.0),
        DVec3::new(x, y - r, 0.0),
    ];
    if clockwise {
        ring.reverse();
    }
    ring
}

/// The square `[lo, hi]` squared in the plane `z = 0`, counter-clockwise or clockwise.
fn square(lo: f64, hi: f64, clockwise: bool) -> Vec<DVec3> {
    let mut ring = vec![
        DVec3::new(lo, lo, 0.0),
        DVec3::new(hi, lo, 0.0),
        DVec3::new(hi, hi, 0.0),
        DVec3::new(lo, hi, 0.0),
    ];
    if clockwise {
        ring.reverse();
    }
    ring
}

/// The centre of a triangle.
fn centroid(tri: &[DVec3; 3]) -> DVec3 {
    (tri[0] + tri[1] + tri[2]) / 3.0
}

/// The area of the triangles.
fn total_area(triangles: &[[DVec3; 3]]) -> f64 {
    triangles
        .iter()
        .map(|t| 0.5 * (t[1] - t[0]).cross(t[2] - t[0]).length())
        .sum()
}

/// The whole face of a cavity, an island and a hole in the island: no triangle lies in
/// the island's hole or in the cavity. (A guard of the result; the choice of the hole's outline
/// is pinned by `a_hole_joins_the_smallest_outline_that_contains_it`.)
#[test]
fn a_hole_in_an_island_is_cut_out_of_the_island_not_of_the_outer_outline() {
    let loops = [
        square(0.0, 20.0, false),
        square(4.0, 16.0, true),
        square(8.0, 12.0, false),
        square(9.0, 11.0, true),
    ];
    let triangles = triangulate(&loops, DVec3::Z, 1e-12);
    let inside = |p: DVec3, lo: f64, hi: f64| p.x > lo && p.x < hi && p.y > lo && p.y < hi;
    for tri in &triangles {
        let c = centroid(tri);
        let material = (inside(c, 0.0, 20.0) && !inside(c, 4.0, 16.0))
            || (inside(c, 8.0, 12.0) && !inside(c, 9.0, 11.0));
        assert!(
            material,
            "a triangle of the face lies in a hole or the cavity at {c}"
        );
    }
    let expected = (400.0 - 144.0) + (16.0 - 4.0);
    assert!((total_area(&triangles) - expected).abs() < 1e-9);
}

/// Of the outlines that contain a hole's point the innermost (smallest) one is its home,
/// whatever the order of the outlines: the first containing outline would give the outer one
/// for a hole inside an island. (Once a cavity is bridged into the outer ring the outer ring no
/// longer contains the island, so the whole face cannot tell the two rules apart; the choice
/// itself is what is pinned here, on rings not yet merged.)
#[test]
fn a_hole_joins_the_smallest_outline_that_contains_it() {
    let flat = |p: DVec3| (p.x, p.y);
    let area = |side: f64| side * side;
    for (outlines, areas, island) in [
        (
            vec![square(0.0, 20.0, false), square(8.0, 12.0, false)],
            vec![area(20.0), area(4.0)],
            1,
        ),
        (
            vec![square(8.0, 12.0, false), square(0.0, 20.0, false)],
            vec![area(4.0), area(20.0)],
            0,
        ),
    ] {
        let outer = 1 - island;
        assert_eq!(
            home_outline(&outlines, &areas, (10.0, 10.0), &flat),
            Some(island)
        );
        assert_eq!(
            home_outline(&outlines, &areas, (2.0, 2.0), &flat),
            Some(outer)
        );
        assert_eq!(home_outline(&outlines, &areas, (30.0, 2.0), &flat), None);
    }
}

/// The first hole of the bridge fixture (its rightmost vertex is `(9, 4)`), the second hole
/// (centre `(8.4, 2)`, radius 0.5) and the outline whose nearest vertex to `(9, 4)` is `(8.6, 0)`.
fn bridge_fixture() -> (Vec<DVec3>, Vec<DVec3>, Vec<DVec3>) {
    let outline = vec![
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(8.6, 0.0, 0.0),
        DVec3::new(20.0, 0.0, 0.0),
        DVec3::new(20.0, 10.0, 0.0),
        DVec3::new(0.0, 10.0, 0.0),
    ];
    (
        outline,
        diamond(8.0, 4.0, 1.0, true),
        diamond(8.4, 2.0, 0.5, true),
    )
}

/// The bridge of a hole is tested against the holes not joined yet. The straight bridge
/// from `(9, 4)` to the nearest outline vertex `(8.6, 0)` passes through the second hole, so it
/// must not be taken.
#[test]
fn a_bridge_does_not_pass_through_a_hole_that_is_not_joined_yet() {
    let (outline, first, second) = bridge_fixture();
    let flat = |p: DVec3| (p.x, p.y);
    let joined = bridge(&outline, &first, std::slice::from_ref(&second), &flat);
    let (start, nearest) = (DVec3::new(9.0, 4.0, 0.0), DVec3::new(8.6, 0.0, 0.0));
    for (i, &a) in joined.iter().enumerate() {
        let b = joined[(i + 1) % joined.len()];
        assert!(
            !((a == start && b == nearest) || (a == nearest && b == start)),
            "the bridge runs through the second hole"
        );
    }
}

/// The face through two holes, one on the straight bridge of the other, is filled exactly
/// and no triangle lies in either hole.
#[test]
fn a_face_with_a_hole_on_the_bridge_of_another_is_filled_without_covering_a_hole() {
    let loops: [Vec<DVec3>; 3] = bridge_fixture().into();
    let triangles = triangulate(&loops, DVec3::Z, 1e-12);
    for tri in &triangles {
        let c = centroid(tri);
        let in_first = (c.x - 8.0).abs() + (c.y - 4.0).abs() < 1.0;
        let in_second = (c.x - 8.4).abs() + (c.y - 2.0).abs() < 0.5;
        assert!(!in_first && !in_second, "a triangle covers a hole at {c}");
    }
    assert!((total_area(&triangles) - (200.0 - 2.0 - 0.5)).abs() < 1e-9);
}
