//! The mesh shell line query: what it tests and when it stops early.

use super::{
    mesh::{MeshData, scan_line},
    test_support::cube_parts,
};
use glam::DVec3;

fn cube() -> (MeshData, usize) {
    let (vertices, triangles) = cube_parts(DVec3::ZERO, 1.0);
    let count = triangles.len();
    (MeshData::new(vertices, triangles), count)
}

/// A line that misses the bounding box of the shell is rejected before the triangle loop,
/// so it tests no triangle at all (the probe counts the triangles tested), including a line
/// parallel to an axis and outside the box and one that passes the box slabs diagonally.
#[test]
fn a_line_that_misses_the_bounding_box_tests_no_triangle() {
    let (mesh, _) = cube();
    let lines = [
        ([-3.0, 5.0, 0.0], [6.0, 0.0, 0.0]),
        ([-3.0, 0.0, 5.0], [6.0, 0.0, 0.0]),
        ([5.0, 5.0, 5.0], [1.0, -1.0, 0.0]),
        ([0.0, 3.0, 0.0], [0.0, 0.0, 1.0]),
    ];
    for (p0, dv) in lines {
        let (spans, tested) = scan_line(&mesh, p0, dv);
        assert_eq!(tested, 0, "{p0:?} {dv:?}");
        assert_eq!(spans.as_slice().len(), 0, "{p0:?} {dv:?}");
    }
}

/// A line through the box does run the triangle loop (every triangle once) and finds the
/// two crossings of the cube, so the early exit does not hide real crossings.
#[test]
fn a_line_through_the_bounding_box_tests_every_triangle_once() {
    let (mesh, count) = cube();
    let (spans, tested) = scan_line(&mesh, [-3.0, 0.1, 0.2], [6.0, 0.0, 0.0]);
    assert_eq!(tested, count);
    let spans = spans.as_slice();
    assert_eq!(spans.len(), 1);
    assert!((spans[0].0 - 1.0 / 3.0).abs() < 1e-12);
    assert!((spans[0].1 - 2.0 / 3.0).abs() < 1e-12);
}

fn clip_cube(from: DVec3, to: DVec3) -> Option<(f64, f64)> {
    let displacement = to - from;
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for (p, d) in from.to_array().into_iter().zip(displacement.to_array()) {
        if d == 0.0 {
            if p.abs() > 1.0 {
                return None;
            }
        } else {
            let a = (-1.0 - p) / d;
            let b = (1.0 - p) / d;
            lo = lo.max(a.min(b));
            hi = hi.min(a.max(b));
        }
    }
    (hi > lo).then_some((lo, hi))
}

#[test]
fn cube_grazing_crossings_and_coplanar_runs_match_half_space_clipping() {
    let (vertices, triangles) = cube_parts(DVec3::ZERO, 1.0);
    let alternative = vec![
        [0, 3, 1],
        [3, 2, 1],
        [4, 5, 7],
        [5, 6, 7],
        [0, 1, 4],
        [1, 5, 4],
        [3, 7, 2],
        [7, 6, 2],
        [0, 4, 3],
        [4, 7, 3],
        [1, 2, 5],
        [2, 6, 5],
    ];
    let fixtures = [
        ([0.0, 2.0, 0.0], [3.0, -1.0, 0.0]),  // isolated edge
        ([0.0, 2.0, 2.0], [3.0, -1.0, -1.0]), // isolated vertex
        ([-2.0, -2.0, 0.0], [2.0, 2.0, 0.0]), // genuine edge crossings
        ([0.4, 0.0, 0.0], [3.0, 0.0, 0.0]),   // starts inside
        ([-2.0, 1.0, 1.0], [2.0, 1.0, 1.0]),  // along an edge
        ([-2.0, 1.0, 0.2], [2.0, 1.0, 0.2]),  // along a face
        ([-2.0, 1.0 - 1e-10, 0.2], [2.0, 1.0 + 1e-10, 0.2]), // near-coplanar
    ];
    for tri in [triangles, alternative] {
        assert_eq!(super::mesh::check(&vertices, &tri), Ok(()));
        let mesh = MeshData::new(vertices.clone(), tri);
        for (from, to) in fixtures {
            let (a, b) = (DVec3::from_array(from), DVec3::from_array(to));
            let (mut want, mut actual) = (0.0, 0.0);
            for (p, q) in [(a, b), (b, a), (a, a.lerp(b, 0.4)), (a.lerp(b, 0.4), b)] {
                let clipped = clip_cube(p, q);
                let (spans, _) = scan_line(&mesh, p.to_array(), (q - p).to_array());
                assert_eq!(
                    spans.as_slice().len(),
                    usize::from(clipped.is_some()),
                    "{p:?} {q:?}"
                );
                if let Some((lo, hi)) = clipped {
                    let (x, y) = spans.as_slice()[0];
                    assert!(
                        (lo - x).abs() < 2e-6 && (hi - y).abs() < 2e-6,
                        "{p:?} {q:?}"
                    );
                    want = (hi - lo).mul_add(p.distance(q), want);
                    actual = (y - x).mul_add(p.distance(q), actual);
                }
            }
            assert!((3.0 * (actual - want)).abs() < 2e-5, "optical depth");
        }
    }
}

#[test]
fn open_shell_fails_validation_and_a_translated_closed_shell_does_not() {
    let (vertices, mut triangles) = cube_parts(DVec3::splat(1e9), 1.0);
    assert_eq!(super::mesh::check(&vertices, &triangles), Ok(()));
    triangles.pop();
    assert_eq!(
        super::mesh::check(&vertices, &triangles),
        Err(super::MeshProblem::NotClosed)
    );
    let mesh = MeshData::new(vertices, triangles);
    let (spans, tested) = scan_line(&mesh, [1e9 - 2.0, 1e9, 1e9], [4.0, 0.0, 0.0]);
    assert_eq!(spans.as_slice().len(), 0);
    assert_eq!(tested, 0);
}
