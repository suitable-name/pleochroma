//! Tests of the defects a scan brings: flat stitching triangles, inclusions that wrap others,
//! loose shells, coordinates far from the origin, and the queries that share work.

use super::{
    build::NESTING_TRIANGLE_TESTS,
    geometry::{index_u32, ray_box_interval},
    tests::{cube_shell, shells, solid},
    triangulate::triangulate,
    *,
};
use crate::rough_plan::shape::mesh_fixture::{C_SHAPE_OBJ, CUBE_OBJ, icosphere, parse_obj};

/// A zero-area stitching triangle does not open a watertight mesh.
#[test]
fn a_flat_stitching_triangle_leaves_a_closed_mesh_closed() {
    // A vertex `m` in the middle of the cube's edge `a b`: the face on one side is triangulated
    // through it, the other face keeps the whole edge, and a triangle `b a m` without area
    // stitches the two. Every edge of this surface has two users until the flat triangle goes.
    let (mut points, mut tris) = parse_obj(CUBE_OBJ);
    let [a, b, _] = tris[0];
    let across = tris
        .iter()
        .position(|tri| (0..3).any(|j| tri[j] == b && tri[(j + 1) % 3] == a))
        .expect("a triangle on the other side of the edge");
    let x = tris[across]
        .into_iter()
        .find(|&v| v != a && v != b)
        .expect("a third corner");
    let m = index_u32(points.len());
    points.push(points[a as usize].midpoint(points[b as usize]));
    tris[across] = [b, m, x];
    tris.push([m, a, x]);
    tris.push([b, a, m]);

    let mesh = RoughMesh::new(&points, &tris).expect("the surface is closed");
    assert_eq!(mesh.repair_note(), None, "nothing was repaired");
    assert_eq!(mesh.vertices().len(), 9, "the middle vertex stays");
    assert!((mesh.volume() - 8000.0).abs() < 1e-6, "{}", mesh.volume());
    // No triangle of the mesh is flat.
    for t in 0..index_u32(mesh.triangles().len()) {
        assert!(mesh.triangle_plane(t).0.length() > 0.5, "triangle {t}");
    }
}

/// The mesh build refuses an inclusion wrapped around an existing one.
/// An inclusion that wraps an inclusion or a hollow of the rough is refused.
#[test]
fn an_inclusion_wrapped_around_an_existing_one_is_refused() {
    let one = RoughMesh::with_inclusions(&solid(0.0, 20.0), &[solid(8.0, 12.0)]).expect("one");
    assert_eq!(
        RoughMesh::with_inclusions(&one, &[solid(5.0, 15.0)]),
        Err(MeshError::InclusionsOverlap)
    );
    // The same for a hollow of the rough's own mesh.
    let (points, tris) = shells(&[(0.0, 20.0, false), (8.0, 12.0, true)]);
    let hollow = RoughMesh::new(&points, &tris).expect("a hollow cube");
    assert_eq!(
        RoughMesh::with_inclusions(&hollow, &[solid(5.0, 15.0)]),
        Err(MeshError::InclusionsOverlap)
    );
    // Beside it is fine.
    assert!(RoughMesh::with_inclusions(&one, &[solid(14.0, 18.0)]).is_ok());
}

#[test]
fn loose_shells_inside_a_body_are_cavities_whichever_way_they_are_wound() {
    // Five small cubes inside the body, wound alternately in and out: each is a void.
    let mut parts = vec![(0.0, 20.0, false)];
    parts.extend((0..5).map(|i| {
        let lo = 3.0_f64.mul_add(f64::from(i), 2.0);
        (lo, lo + 2.0, i % 2 == 0)
    }));
    let (points, tris) = shells(&parts);
    let mesh = RoughMesh::new(&points, &tris).expect("a body with five voids");
    assert!(
        (mesh.volume() - 5.0_f64.mul_add(-8.0, 8000.0)).abs() < 1e-6,
        "{}",
        mesh.volume()
    );
    assert!(!mesh.contains_point(DVec3::splat(3.0)), "inside a void");
    assert!(mesh.contains_point(DVec3::splat(4.5)), "between two voids");
}

/// The nesting of many loose shells casts its rays through the BVH, so the triangle tests
/// stay a small fraction of one test of every body triangle per shell.
///
/// The body is an icosphere of 20,480 triangles with 216 small cubes inside it (217 shells).
/// The old scan tested every triangle of the body for each cube's probe, three rays each, about
/// `216 * 3 * 20,480 = 13 million` tests (the box of the body holds every probe). The BVH walk
/// visits a few hundred candidate triangles per ray, about `651 * 400 = 260,000` at the most,
/// below the bound of a sixteenth of `shells * body triangles` (278,000).
#[test]
fn shell_nesting_does_not_test_every_triangle_against_every_shell() {
    let (sphere_points, sphere_tris) = icosphere(5, 100.0);
    let body_triangles = sphere_tris.len();
    assert_eq!(body_triangles, 20_480);
    let body = RoughMesh::new(&sphere_points, &sphere_tris).expect("a closed sphere");
    let (mut points, mut tris) = (sphere_points, sphere_tris);
    for i in 0..6_u32 {
        for j in 0..6_u32 {
            for k in 0..6_u32 {
                let (small, small_tris) = cube_shell(0.0, 4.0, false);
                let offset = DVec3::new(f64::from(i), f64::from(j), f64::from(k)) * 20.0
                    + DVec3::splat(-50.0);
                let base = index_u32(points.len());
                points.extend(small.into_iter().map(|p| p + offset));
                tris.extend(small_tris.into_iter().map(|tri| tri.map(|v| v + base)));
            }
        }
    }
    let shell_count = 217;
    assert_eq!(tris.len(), body_triangles + 216 * 12);
    NESTING_TRIANGLE_TESTS.with(|count| count.set(0));
    let mesh = RoughMesh::new(&points, &tris).expect("a body with 216 voids");
    let tested = NESTING_TRIANGLE_TESTS.with(std::cell::Cell::get);
    // Every cube is a void inside the body, whichever way it is wound.
    let expected = 216.0f64.mul_add(-64.0, body.volume());
    assert!((mesh.volume() - expected).abs() < 1e-3, "{}", mesh.volume());
    assert!(tested > 0, "the nesting ran and was counted");
    assert!(
        tested * 16 < shell_count * body_triangles,
        "{tested} triangle tests for {shell_count} shells over {body_triangles} body triangles"
    );
}

/// The float to `i64` conversion of the weld grid and the self-intersection report truncates
/// toward zero and saturates, as a cast does.
#[test]
fn the_cast_free_float_to_i64_conversion_truncates_and_saturates() {
    use super::geometry::saturating_i64;
    for (x, expected) in [
        (0.0, 0),
        (-0.0, 0),
        (0.9, 0),
        (-0.9, 0),
        (1.0, 1),
        (-1.0, -1),
        (2.5, 2),
        (-2.5, -2),
        (4_503_599_627_370_497.0, 4_503_599_627_370_497),
        (-9_007_199_254_740_993.0, -9_007_199_254_740_992),
        (1.0e18, 1_000_000_000_000_000_000),
        (9.2e18, 9_200_000_000_000_000_000),
        (1.0e19, i64::MAX),
        (-1.0e19, i64::MIN),
        (f64::INFINITY, i64::MAX),
        (f64::NEG_INFINITY, i64::MIN),
        (f64::NAN, 0),
        (-9_223_372_036_854_775_808.0, i64::MIN),
    ] {
        assert_eq!(saturating_i64(x), expected, "{x}");
    }
}

#[test]
fn a_mesh_far_from_the_origin_still_welds() {
    // Coordinates near 1e9 with copies of every corner a unit in the last place apart: the weld
    // grid counts from the mesh's own corner, so the copies meet.
    let (points, tris) = parse_obj(CUBE_OBJ);
    let far = 1.0e9;
    let mut split = Vec::new();
    for (i, tri) in tris.iter().enumerate() {
        for &v in tri {
            let p = points[v as usize];
            let x = far + p.x;
            let x = if i % 2 == 0 { x - 1.2e-7 } else { x + 1.2e-7 };
            split.push(DVec3::new(x, p.y, p.z));
        }
    }
    let split_tris: Vec<[u32; 3]> = (0..index_u32(tris.len()))
        .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    let mesh = RoughMesh::new(&split, &split_tris).expect("welds shut");
    assert_eq!(mesh.vertices().len(), 8);
    assert!((mesh.volume() - 8000.0).abs() < 1e-2, "{}", mesh.volume());
}

#[test]
fn a_translated_mesh_answers_as_one_built_in_place() {
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let mesh = RoughMesh::new(&points, &tris).expect("a C");
    let by = DVec3::new(3.5, -2.25, 100.0);
    let moved = mesh.translated(by).expect("moves");
    let shifted: Vec<DVec3> = points.iter().map(|&p| p + by).collect();
    let fresh = RoughMesh::new(&shifted, &tris).expect("a C in place");
    assert_eq!(moved.vertices(), fresh.vertices());
    let at = |p: [f64; 3]| (DVec3::from(p) + by).to_array();
    for (min, max) in [
        ([1.0; 3], [5.0; 3]),
        ([12.0, 7.0, 3.0], [18.0, 13.0, 9.0]),
        ([8.0, 2.0, 2.0], [12.0, 8.0, 8.0]),
        ([0.0; 3], [20.0; 3]),
    ] {
        assert_eq!(
            moved.box_state(at(min), at(max), 0.1),
            fresh.box_state(at(min), at(max), 0.1),
            "{min:?} {max:?}"
        );
    }
    for p in [
        [2.0; 3],
        [15.0, 10.0, 10.0],
        [15.0, 2.0, 10.0],
        [9.9, 10.0, 1.0],
    ] {
        assert_eq!(
            moved.contains_point(DVec3::from(at(p))),
            fresh.contains_point(DVec3::from(at(p))),
            "{p:?}"
        );
    }
}

/// A scaled copy is one mesh build (`scaled_and_translated`), bit for bit what scaling and
/// then moving gave with two builds.
#[test]
fn scaling_and_moving_in_one_build_equals_scaling_then_moving() {
    let (points, tris) = parse_obj(C_SHAPE_OBJ);
    let plain = RoughMesh::new(&points, &tris).expect("a C");
    let held = RoughMesh::with_inclusions(&solid(0.0, 20.0), &[solid(8.0, 12.0)]).expect("one");
    let by = DVec3::new(-3.5, 2.25, 0.1);
    for mesh in [&plain, &held] {
        for factor in [0.37, 1.0, 1.02, 2.5] {
            let together = mesh.scaled_and_translated(factor, by).expect("builds");
            let apart = mesh
                .scaled(factor)
                .and_then(|scaled| scaled.translated(by))
                .expect("builds");
            assert_eq!(together, apart, "factor {factor}");
            let bits = |m: &RoughMesh| -> Vec<[u64; 3]> {
                m.vertices()
                    .iter()
                    .map(|v| v.to_array().map(f64::to_bits))
                    .collect()
            };
            assert_eq!(bits(&together), bits(&apart), "factor {factor}");
            assert_eq!(together.volume().to_bits(), apart.volume().to_bits());
        }
    }
    for factor in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(plain.scaled_and_translated(factor, by).is_none());
    }
}

#[test]
fn a_ray_along_a_slab_plane_of_a_box_is_not_skipped() {
    let (min, max) = (DVec3::ZERO, DVec3::splat(20.0));
    // The ray runs along z at x = 0 (the box's own plane): its inverse direction is infinite on
    // x and y, and `0 * inf` must not poison the slab.
    let inv = DVec3::new(f64::INFINITY, f64::INFINITY, 1.0);
    let (enter, exit) = ray_box_interval(DVec3::new(0.0, 0.0, -5.0), inv, min, max);
    assert!(
        (enter - 5.0).abs() < 1e-12 && (exit - 25.0).abs() < 1e-12,
        "{enter} {exit}"
    );
    // Off the box on x it misses.
    let (enter, exit) = ray_box_interval(DVec3::new(-1.0, 0.0, -5.0), inv, min, max);
    assert!(exit < enter, "{enter} {exit}");
    // A finite inverse is the plain slab test.
    let (enter, exit) = ray_box_interval(
        DVec3::new(-5.0, 10.0, 10.0),
        DVec3::new(1.0, f64::INFINITY, f64::INFINITY),
        min,
        max,
    );
    assert!((enter - 5.0).abs() < 1e-12 && (exit - 25.0).abs() < 1e-12);
}

/// The area of the triangles.
fn area(triangles: &[[DVec3; 3]]) -> f64 {
    triangles
        .iter()
        .map(|[a, b, c]| 0.5 * (*b - *a).cross(*c - *a).length())
        .sum()
}

/// The square `[lo, hi]` squared in the plane `z = 0`, counter-clockwise about +z, or clockwise.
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

#[test]
fn a_face_with_a_cavity_an_island_and_a_hole_in_the_island_is_filled_exactly() {
    // 20 x 20, less a 12 x 12 cavity, plus an 4 x 4 island in it, less a 2 x 2 hole in the island.
    let loops = [
        square(0.0, 20.0, false),
        square(4.0, 16.0, true),
        square(8.0, 12.0, false),
        square(9.0, 11.0, true),
    ];
    let triangles = triangulate(&loops, DVec3::Z, 1e-12);
    let expected = (400.0 - 144.0) + (16.0 - 4.0);
    assert!(
        (area(&triangles) - expected).abs() < 1e-9,
        "{}",
        area(&triangles)
    );
}

#[test]
fn holes_in_a_row_are_bridged_without_crossing_each_other() {
    // Three holes in line, the bridge of each to the outline passing near the next.
    let loops = [
        square(0.0, 30.0, false),
        square(2.0, 6.0, true),
        square(10.0, 14.0, true),
        square(18.0, 22.0, true),
    ];
    let triangles = triangulate(&loops, DVec3::Z, 1e-12);
    assert!(
        (area(&triangles) - (900.0 - 48.0)).abs() < 1e-9,
        "{}",
        area(&triangles)
    );
}
