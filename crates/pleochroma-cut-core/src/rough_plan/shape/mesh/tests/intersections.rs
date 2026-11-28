//! Tests of the self-intersection search.

use super::*;
use crate::rough_plan::shape::mesh::intersect::first_self_intersections;

// ---- self-intersection ----

/// A triangle soup of `triangles` (three corners each, no shared vertex numbers).
fn soup(triangles: &[[DVec3; 3]]) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let points: Vec<DVec3> = triangles.iter().flatten().copied().collect();
    let tris = (0..index_u32(triangles.len()))
        .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    (points, tris)
}

#[test]
fn two_triangles_that_pierce_each_other_are_found() {
    let flat = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(10.0, 0.0, 0.0),
        DVec3::new(0.0, 10.0, 0.0),
    ];
    let spike = [
        DVec3::new(2.0, 2.0, -5.0),
        DVec3::new(6.0, 2.0, 5.0),
        DVec3::new(2.0, 6.0, 5.0),
    ];
    let (points, tris) = soup(&[flat, spike]);
    let found = first_self_intersections(&points, &tris, 10.0, 16);
    assert_eq!(found, [(0, 1)]);
    assert_eq!(first_self_intersections(&points, &tris, 10.0, 16), found);
}

#[test]
fn a_vertex_resting_on_a_face_is_touching_not_crossing() {
    let flat = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(10.0, 0.0, 0.0),
        DVec3::new(0.0, 10.0, 0.0),
    ];
    let resting = [
        DVec3::new(2.0, 2.0, 0.0),
        DVec3::new(6.0, 2.0, -5.0),
        DVec3::new(2.0, 6.0, -5.0),
    ];
    let (points, tris) = soup(&[flat, resting]);
    assert_eq!(
        first_self_intersections(&points, &tris, 10.0, 16),
        Vec::<(u32, u32)>::new()
    );
}

#[test]
fn triangles_that_share_a_vertex_are_not_compared() {
    let a = [
        DVec3::ZERO,
        DVec3::new(10.0, 0.0, 0.0),
        DVec3::new(0.0, 10.0, 0.0),
    ];
    let points = vec![
        a[0],
        a[1],
        a[2],
        DVec3::new(2.0, 2.0, -5.0),
        DVec3::new(2.0, 6.0, 5.0),
    ];
    // The second triangle uses vertex 1 of the first and pierces it.
    let tris = [[0, 1, 2], [1, 3, 4]];
    assert_eq!(
        first_self_intersections(&points, &tris, 10.0, 16),
        Vec::<(u32, u32)>::new()
    );
}

#[test]
fn coplanar_overlapping_triangles_are_found_and_disjoint_ones_are_not() {
    let a = [
        DVec3::ZERO,
        DVec3::new(10.0, 0.0, 0.0),
        DVec3::new(0.0, 10.0, 0.0),
    ];
    let overlap = [
        DVec3::new(2.0, 2.0, 0.0),
        DVec3::new(12.0, 2.0, 0.0),
        DVec3::new(2.0, 12.0, 0.0),
    ];
    let apart = overlap.map(|p| p + DVec3::new(20.0, 0.0, 0.0));
    let (points, tris) = soup(&[a, overlap]);
    assert_eq!(first_self_intersections(&points, &tris, 10.0, 16), [(0, 1)]);
    let (points, tris) = soup(&[a, apart]);
    assert_eq!(
        first_self_intersections(&points, &tris, 10.0, 16),
        Vec::<(u32, u32)>::new()
    );
    // The same triangle twice, under other vertex numbers.
    let (points, tris) = soup(&[a, a]);
    assert_eq!(first_self_intersections(&points, &tris, 10.0, 16), [(0, 1)]);
}

#[test]
fn the_search_stops_at_the_limit() {
    let flat = [
        DVec3::ZERO,
        DVec3::new(10.0, 0.0, 0.0),
        DVec3::new(0.0, 10.0, 0.0),
    ];
    let spikes: Vec<[DVec3; 3]> = (0..5)
        .map(|k| {
            let shift = DVec3::new(0.0, 0.0, f64::from(k) * 1e-3);
            [
                DVec3::new(2.0, 2.0, -5.0) + shift,
                DVec3::new(6.0, 2.0, 5.0) + shift,
                DVec3::new(2.0, 6.0, 5.0) + shift,
            ]
        })
        .collect();
    let mut all = vec![flat];
    all.extend(spikes);
    let (points, tris) = soup(&all);
    assert_eq!(first_self_intersections(&points, &tris, 10.0, 3).len(), 3);
}

#[test]
fn two_cubes_overlapping_by_half_are_a_self_intersecting_mesh() {
    let (points, tris) = shells(&[(0.0, 10.0, false), (5.0, 15.0, false)]);
    let error = RoughMesh::new(&points, &tris).expect_err("the cubes cross");
    let MeshError::SelfIntersecting { count, first_at } = error else {
        panic!("not a crossing: {error:?}");
    };
    assert!(count >= 1);
    // The first crossing is on a surface of the first cube, inside the second one's box.
    let [x, y, z] = first_at.map(|v| v as f64 / 100.0);
    assert!((0.0..=10.0).contains(&x) && (0.0..=10.0).contains(&y) && (0.0..=10.0).contains(&z));
    let text = error.to_string();
    assert!(
        text.contains("crosses itself") && text.contains("near x"),
        "{text}"
    );
}

#[test]
fn a_cube_with_a_nested_cavity_does_not_cross_itself() {
    let (points, tris) = shells(&[(0.0, 20.0, false), (5.0, 10.0, true)]);
    let mesh = RoughMesh::new(&points, &tris).expect("a hollow cube");
    assert!((mesh.volume() - (8000.0 - 125.0)).abs() < 1e-9);
    assert_eq!(mesh.repair_note(), None);
}

#[test]
fn the_fixtures_and_smooth_scans_do_not_cross_themselves() {
    for text in [C_SHAPE_OBJ, CUBE_OBJ] {
        let (points, tris) = parse_obj(text);
        assert_eq!(
            first_self_intersections(&points, &tris, 20.0, 16),
            Vec::<(u32, u32)>::new()
        );
    }
    let (points, tris) = icosphere(3, 10.0);
    assert_eq!(
        first_self_intersections(&points, &tris, 20.0, 16),
        Vec::<(u32, u32)>::new()
    );
    let (points, tris) = crate::rough_plan::shape::mesh_fixture::noisy_c_shape(2, 0.3);
    assert_eq!(
        first_self_intersections(&points, &tris, 20.0, 16),
        Vec::<(u32, u32)>::new()
    );
}
