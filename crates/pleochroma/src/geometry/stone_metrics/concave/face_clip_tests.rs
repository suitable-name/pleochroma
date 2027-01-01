//! `faces` against the plain clip loop, and `clip_owned` against `clip`.

use glam::{DVec3, Vec3};

use super::{Edge, Plane, Poly, Polytope, TOOL_SEGMENTS, faces, polytope};
use crate::geometry::tool::{ToolPrimitive, ToolSweep};

/// A ring whose indices no longer fit `u32` is the resource limit, not a panic; a
/// ring that fits keeps its first index and length.
#[test]
fn ring_indices_refuse_counts_beyond_the_u32_index_buffer() {
    use super::ring_indices;
    use crate::geometry::stone_metrics::SolidIncompleteReason::ResourceLimit;

    assert_eq!(ring_indices(10, 4), Ok((10, 4)));
    let last = u32::MAX as usize;
    assert_eq!(ring_indices(last - 5, 4), Ok((u32::MAX - 5, 4)));
    assert_eq!(
        ring_indices(last - 4, 4),
        Err(ResourceLimit),
        "base + 1 + k overflows"
    );
    assert_eq!(ring_indices(0, last), Err(ResourceLimit));
    #[cfg(target_pointer_width = "64")]
    {
        assert_eq!(ring_indices(last + 1, 3), Err(ResourceLimit));
        assert_eq!(ring_indices(3, last + 1), Err(ResourceLimit));
    }
}

/// The faces of `pt` by plain [`Poly::clip`] against every other plane.
fn faces_reference(pt: &Polytope) -> Vec<Poly> {
    let big = 4.0 * pt.radius;
    let min_area = 1e-14 * pt.radius * pt.radius;
    let mut out = Vec::new();
    for (i, &(normal, offset)) in pt.planes.iter().enumerate() {
        let tangent = normal.any_orthonormal_vector();
        let bitangent = normal.cross(tangent);
        let foot = pt.centre + normal * (offset - normal.dot(pt.centre));
        let mut poly = Some(Poly::new(
            vec![
                foot - tangent * big - bitangent * big,
                foot + tangent * big - bitangent * big,
                foot + tangent * big + bitangent * big,
                foot - tangent * big + bitangent * big,
            ],
            Edge::Hidden,
        ));
        for (j, &(n2, m2)) in pt.planes.iter().enumerate() {
            if j != i {
                poly = poly.and_then(|piece| piece.clip(n2, m2, Edge::Hidden));
            }
        }
        if let Some(mut piece) = poly
            && piece.vector_area().length() > min_area
        {
            piece.touched = false;
            out.push(piece);
        }
    }
    out
}

fn bits(v: DVec3) -> [u64; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

fn assert_same_polys(a: &Poly, b: &Poly, label: &str) {
    assert_eq!(a.v.len(), b.v.len(), "{label}: vertex count");
    for (p, q) in a.v.iter().zip(&b.v) {
        assert_eq!(bits(*p), bits(*q), "{label}: vertex");
    }
    assert_eq!(a.e, b.e, "{label}: edges");
    assert_eq!(a.touched, b.touched, "{label}: touched");
}

/// `faces` returns, bit for bit, what the plain clip loop returns.
#[test]
fn faces_equal_the_faces_of_the_plain_clip_loop() {
    let axis = Vec3::new(0.3, -0.5, 0.8).normalize();
    let centre = Vec3::new(0.2, -0.1, 0.4);
    let shapes = [
        ToolPrimitive::ball(centre, 0.45),
        ToolPrimitive::cylinder(centre, axis, 0.3, 0.8),
        ToolPrimitive::frustum(centre, axis, 0.5, 0.2, 0.6),
        ToolPrimitive::bicone(centre, axis, 0.5, 0.6),
        ToolPrimitive::bicone(centre, axis, 0.5, 0.4).with_sweep(
            ToolSweep::AlongAxis,
            0.2,
            Vec3::ZERO,
        ),
        ToolPrimitive::ball(centre, 0.4).with_sweep(ToolSweep::AcrossAxis, 0.3, Vec3::X),
    ];
    for tool in shapes {
        for segments in [TOOL_SEGMENTS, 8] {
            let pt = polytope(&tool, segments).expect("a valid tool has a polytope");
            let want = faces_reference(&pt);
            let got = faces(&pt);
            assert_eq!(got.len(), want.len(), "{tool:?} at {segments}: face count");
            for (a, b) in got.iter().zip(&want) {
                assert_same_polys(a, b, &format!("{tool:?} at {segments}"));
            }
        }
    }
}

/// `clip_owned` and `clip` agree when the plane misses, cuts and removes the polygon.
#[test]
fn clip_owned_equals_clip() {
    let square = Poly::new(
        vec![
            DVec3::new(-1.0, -1.0, 0.0),
            DVec3::new(1.0, -1.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(-1.0, 1.0, 0.0),
        ],
        Edge::Hidden,
    );
    let planes: [Plane; 3] = [(DVec3::X, 2.0), (DVec3::X, 0.25), (DVec3::X, -2.0)];
    for (k, &(normal, offset)) in planes.iter().enumerate() {
        let by_ref = square.clip(normal, offset, Edge::Visible);
        let by_value = square.clone().clip_owned(normal, offset, Edge::Visible);
        match (by_ref, by_value) {
            (Some(left), Some(right)) => assert_same_polys(&left, &right, &format!("plane {k}")),
            (None, None) => {}
            _ => panic!("plane {k}: one clip kept the polygon, the other removed it"),
        }
    }
    assert!(
        square
            .clone()
            .clip_owned(DVec3::X, 2.0, Edge::Visible)
            .is_some()
    );
    assert!(
        square
            .clone()
            .clip_owned(DVec3::X, -2.0, Edge::Visible)
            .is_none()
    );
    let cut = square
        .clip_owned(DVec3::X, 0.25, Edge::Visible)
        .expect("a cut keeps a part");
    assert!(cut.touched);
}
