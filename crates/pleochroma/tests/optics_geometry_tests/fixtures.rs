//! Shared test fixtures for `GemPolyhedron` topology checks, used by both the B-Rep
//! reconstruction tests and the real `.asc`-design end-to-end tests.

use pleochroma::geometry::brep::GemPolyhedron;
use std::collections::HashSet;

/// Independently recomputes the polyhedron's edge set and returns `(V, E, F)`.
///
/// The edges come from its public `facet_polygons` field (deliberately not trusting anything
/// internal to `from_planes`). Panics if any edge is not shared by
/// exactly two facets, or if Euler's formula `V - E + F = 2` does not hold.
pub fn assert_euler_formula(hull: &GemPolyhedron) -> (usize, usize, usize) {
    // A polygon is either empty (a plane that touches no vertex) or a real loop: a 1- or
    // 2-vertex loop would be dropped by the filter below and hide a broken reconstruction.
    for (i, p) in hull.facet_polygons.iter().enumerate() {
        assert!(
            p.is_empty() || p.len() >= 3,
            "facet {i} has a degenerate loop of {} vertices",
            p.len()
        );
    }
    let empty: Vec<usize> = hull
        .facet_polygons
        .iter()
        .enumerate()
        .filter(|(_, p)| p.is_empty())
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        empty,
        hull.untouched_planes(),
        "the empty polygons must be exactly the untouched planes"
    );
    let faces: Vec<&Vec<u32>> = hull
        .facet_polygons
        .iter()
        .filter(|p| !p.is_empty())
        .collect();

    let mut edges: HashSet<(u32, u32)> = HashSet::new();
    let mut edge_hits: std::collections::HashMap<(u32, u32), u32> =
        std::collections::HashMap::new();
    for poly in &faces {
        for w in 0..poly.len() {
            let a = poly[w];
            let b = poly[(w + 1) % poly.len()];
            let key = if a < b { (a, b) } else { (b, a) };
            edges.insert(key);
            *edge_hits.entry(key).or_insert(0) += 1;
        }
    }
    for (edge, count) in &edge_hits {
        assert_eq!(
            *count, 2,
            "edge {edge:?} is shared by {count} facets, not exactly 2 (non-manifold mesh)"
        );
    }

    let signed = |n: usize| i64::try_from(n).expect("a hull element count fits in i64");
    let v = hull.vertices.len();
    let e = edges.len();
    let f = faces.len();
    assert_eq!(
        signed(v) - signed(e) + signed(f),
        2,
        "Euler's formula V - E + F = 2 failed: V={v}, E={e}, F={f}"
    );
    (v, e, f)
}
