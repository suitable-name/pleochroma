//! The convex hull with exact visibility, for point sets the float hull cannot build.
//!
//! [`hull_faces`](super::hull_faces) decides "this face sees the point" with a float plane test
//! and a tolerance. On a design outline with clusters of nearly coincident, nearly coplanar
//! corners (two corners 1e-5 apart on a facet edge, say) those decisions can contradict each
//! other: a point sees two faces that share an edge in the same direction, the horizon is no
//! longer a loop, and the face list doubles at every later point that sees the duplicates.
//!
//! Here a face sees a point when the exact orientation of the face's three corners and the
//! point is positive ([`orient3d`]: a float determinant with an error bound, and exact integer
//! arithmetic when the float cannot tell). Exact signs cannot contradict each other, so the hull
//! stays a closed, convex surface; a point exactly on a face is inside. The incremental
//! insertion is the same as `hull_faces`', so the faces are the same where both are right.

use glam::DVec3;
use num_bigint::{BigInt, Sign};

use super::{Face, first_tetrahedron};

/// The sign of the orientation of `d` against the triangle `a`, `b`, `c`: positive when `d` lies
/// on the side the triangle's winding normal `(b - a) x (c - a)` points to, zero when the four
/// points are coplanar. Exact for every finite input.
pub(super) fn orient3d(a: DVec3, b: DVec3, c: DVec3, d: DVec3) -> Sign {
    let (ab, ac, ad) = (b - a, c - a, d - a);
    let det = ab.cross(ac).dot(ad);
    // Each difference is rounded once (relative error <= 2^-53) and the determinant adds a
    // handful of roundings more, so its error stays far below this bound: a float result beyond
    // it has the exact sign.
    let size = |vector: DVec3| vector.abs().element_sum();
    let bound = 1e-12 * size(ab) * size(ac) * size(ad);
    if det > bound {
        return Sign::Plus;
    }
    if det < -bound {
        return Sign::Minus;
    }
    exact_orient3d(a, b, c, d)
}

/// A finite `x` as `(m, e)` with `x = m * 2^e` exactly: the signed 53-bit significand and its
/// power of two (zero is `(0, -1074)`, a subnormal keeps the smallest exponent).
fn split_float(x: f64) -> (i64, i32) {
    let bits = x.to_bits();
    let biased = i32::try_from((bits >> 52) & 0x7ff).expect("an 11-bit exponent fits in i32");
    let fraction = bits & ((1_u64 << 52) - 1);
    let (magnitude, exponent) = if biased == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1_u64 << 52), biased - 1075)
    };
    let magnitude = i64::try_from(magnitude).expect("a 53-bit significand fits in i64");
    let signed = if x.is_sign_negative() {
        -magnitude
    } else {
        magnitude
    };
    (signed, exponent)
}

/// [`orient3d`] in exact integer arithmetic. Every finite `f64` is an integer times a power of
/// two, so after scaling all twelve coordinates by the same power of two (the lowest exponent
/// among them) each one is an exact integer. The determinant is cubic in the coordinates, so the
/// common factor `2^(-3 lowest)` is positive and leaves its sign unchanged.
fn exact_orient3d(origin: DVec3, first: DVec3, second: DVec3, probe: DVec3) -> Sign {
    let parts = [origin, first, second, probe].map(|point| {
        debug_assert!(
            point.is_finite(),
            "orient3d is only called for finite points"
        );
        point.to_array().map(split_float)
    });
    let lowest = parts
        .iter()
        .flatten()
        .map(|&(_, exponent)| exponent)
        .min()
        .unwrap_or(0);
    let exact = |scaled: [(i64, i32); 3]| {
        scaled.map(|(significand, exponent)| {
            let shift =
                usize::try_from(exponent - lowest).expect("no exponent is below the lowest");
            BigInt::from(significand) << shift
        })
    };
    let [origin, first, second, probe] = parts.map(exact);
    let minus = |point: &[BigInt; 3]| -> [BigInt; 3] {
        [
            &point[0] - &origin[0],
            &point[1] - &origin[1],
            &point[2] - &origin[2],
        ]
    };
    let (edge1, edge2, edge3) = (minus(&first), minus(&second), minus(&probe));
    let cross = [
        &edge1[1] * &edge2[2] - &edge1[2] * &edge2[1],
        &edge1[2] * &edge2[0] - &edge1[0] * &edge2[2],
        &edge1[0] * &edge2[1] - &edge1[1] * &edge2[0],
    ];
    let det = &cross[0] * &edge3[0] + &cross[1] * &edge3[1] + &cross[2] * &edge3[2];
    det.sign()
}

/// Whether `faces` are a closed surface: every directed edge belongs to one face and its
/// reverse to exactly one other.
pub(super) fn is_closed_surface(faces: &[Face]) -> bool {
    let mut edges: Vec<(usize, usize)> = faces.iter().flat_map(Face::edges).collect();
    edges.sort_unstable();
    !edges.windows(2).any(|pair| pair[0] == pair[1])
        && edges
            .iter()
            .all(|&(a, b)| edges.binary_search(&(b, a)).is_ok())
}

/// How many hull tolerances a point may lie above a face of a float hull that
/// [`float_hull_is_sound`] still accepts.
pub(super) const SOUND_SLACK: f64 = 10.0;

/// Whether `faces`, built from `pts` with float visibility tests, are the closed convex surface
/// of a hull: a closed surface (see [`is_closed_surface`]) with no point more than `10 * eps`
/// above any face.
///
/// A float hull that fails this was misled by its own tolerance (see the module
/// documentation); [`exact_hull_faces`] builds it again.
pub(super) fn float_hull_is_sound(pts: &[DVec3], faces: &[Face], eps: f64) -> bool {
    let slack = SOUND_SLACK * eps;
    is_closed_surface(faces)
        && faces
            .iter()
            .all(|face| pts.iter().all(|&p| face.n.dot(p) - face.d <= slack))
}

/// The triangles of the convex hull of `pts`, outward wound, with exact visibility; `None` when
/// `pts` has no volume (the same seed test as `hull_faces`). Points are added in index order, so
/// the result is deterministic. Every point is on or inside every face.
pub(super) fn exact_hull_faces(pts: &[DVec3], eps: f64) -> Option<Vec<Face>> {
    let (seed, mut faces) = first_tetrahedron(pts, eps)?;
    for (index, &p) in pts.iter().enumerate() {
        if seed.contains(&index) {
            continue;
        }
        let faces_point =
            |f: &Face| orient3d(pts[f.v[0]], pts[f.v[1]], pts[f.v[2]], p) == Sign::Plus;
        if !faces.iter().any(faces_point) {
            continue;
        }
        let (gone, rest): (Vec<Face>, Vec<Face>) = std::mem::take(&mut faces)
            .into_iter()
            .partition(faces_point);
        faces = rest;
        faces.extend(super::grow::cone_over(pts, &gone, index));
    }
    Some(faces)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The outline corners of a design whose float hull doubles its faces without end.
    const STUCK_OUTLINE: &str = include_str!("testdata/stuck_design_outline.txt");

    fn stuck_points() -> Vec<DVec3> {
        STUCK_OUTLINE
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                let xyz: Vec<f64> = line
                    .split_whitespace()
                    .map(|word| word.parse().expect("a number"))
                    .collect();
                DVec3::new(xyz[0], xyz[1], xyz[2])
            })
            .collect()
    }

    #[test]
    fn orientation_is_exact_where_the_float_cannot_tell() {
        let (a, b, c) = (DVec3::ZERO, DVec3::X, DVec3::Y);
        assert_eq!(orient3d(a, b, c, DVec3::Z), Sign::Plus);
        assert_eq!(orient3d(a, b, c, -DVec3::Z), Sign::Minus);
        assert_eq!(orient3d(a, b, c, DVec3::new(0.3, 0.4, 0.0)), Sign::NoSign);
        // The smallest normal number above the plane: far inside the float bound, decided
        // exactly.
        let tiny = DVec3::new(0.5, 0.5, f64::MIN_POSITIVE);
        assert_eq!(orient3d(a, b, c, tiny), Sign::Plus);
        assert_eq!(orient3d(a, c, b, tiny), Sign::Minus);
    }

    /// Every finite float splits into a significand and a power of two that give it back
    /// exactly: normal and subnormal numbers, both signs, and zero.
    #[test]
    fn a_float_splits_exactly_into_significand_and_power_of_two() {
        assert_eq!(split_float(0.0), (0, -1074));
        assert_eq!(split_float(1.0), (1_i64 << 52, -52));
        assert_eq!(split_float(-0.75), (-(3_i64 << 51), -53));
        assert_eq!(
            split_float(f64::from_bits(1)),
            (1, -1074),
            "the smallest subnormal"
        );
        for x in [1.0e-5, -3.25, 123_456.789, 1.0e300, -2.0e-310] {
            let (significand, exponent) = split_float(x);
            // The significand in two exact halves (53 bits fit in f64), then the power in two
            // steps so neither the significand nor the power over- or underflows.
            let high = i32::try_from(significand >> 26).expect("27 bits");
            let low = i32::try_from(significand & ((1 << 26) - 1)).expect("26 bits");
            let exact = f64::from(high).mul_add(f64::from(1_u32 << 26), f64::from(low));
            let rebuilt = exact * 2_f64.powi(exponent / 2) * 2_f64.powi(exponent - exponent / 2);
            assert_eq!(rebuilt.to_bits(), x.to_bits(), "{x}");
        }
    }

    /// The exact path scales all twelve coordinates by one power of two; a point a subnormal
    /// distance off a plane of large coordinates still gets its sign.
    #[test]
    fn the_exact_sign_holds_across_a_huge_exponent_range() {
        let (a, b, c) = (
            DVec3::ZERO,
            DVec3::new(1.0e300, 0.0, 0.0),
            DVec3::new(0.0, 1.0e300, 0.0),
        );
        let above = DVec3::new(1.0, 1.0, f64::from_bits(1));
        assert_eq!(orient3d(a, b, c, above), Sign::Plus);
        assert_eq!(orient3d(a, b, c, -above), Sign::Minus);
        assert_eq!(orient3d(a, b, c, DVec3::new(-2.5, 7.0, 0.0)), Sign::NoSign);
    }

    #[test]
    fn the_float_hull_hands_a_stuck_outline_to_the_exact_hull_instead_of_hanging() {
        let pts = stuck_points();
        let lo = pts.iter().fold(DVec3::INFINITY, |m, &p| m.min(p));
        let hi = pts.iter().fold(DVec3::NEG_INFINITY, |m, &p| m.max(p));
        let eps = 1e-9 * (hi - lo).max_element();
        let faces = super::super::hull_faces(&pts, eps).expect("the outline has volume");
        assert_eq!(
            faces.iter().map(|f| f.v).collect::<Vec<_>>(),
            exact_hull_faces(&pts, eps)
                .expect("the outline has volume")
                .iter()
                .map(|f| f.v)
                .collect::<Vec<_>>()
        );
    }

    /// The float hull of the first `k` points of the stuck outline, for every `k`, is a closed
    /// surface with no point more than `10 * eps` above a face, whatever the float visibility
    /// tests made of it on the way.
    #[test]
    fn the_float_hull_of_every_prefix_of_a_stuck_outline_is_closed_and_holds_every_point() {
        let pts = stuck_points();
        assert!(pts.len() > 300, "the fixture has {} points", pts.len());
        for k in 4..=pts.len().min(314) {
            let prefix = &pts[..k];
            let lo = prefix.iter().fold(DVec3::INFINITY, |m, &p| m.min(p));
            let hi = prefix.iter().fold(DVec3::NEG_INFINITY, |m, &p| m.max(p));
            let eps = 1e-9 * (hi - lo).max_element();
            let Some(faces) = super::super::hull_faces(prefix, eps) else {
                continue;
            };
            assert!(faces.len() <= 2 * k, "{k} points, {} faces", faces.len());
            let edges: std::collections::BTreeSet<(usize, usize)> =
                faces.iter().flat_map(Face::edges).collect();
            assert_eq!(edges.len(), 3 * faces.len(), "{k} points: a repeated edge");
            for &(a, b) in &edges {
                assert!(edges.contains(&(b, a)), "{k} points: edge {a}-{b} is open");
            }
            for face in &faces {
                for &p in prefix {
                    assert!(
                        face.n.dot(p) - face.d <= 10.0 * eps,
                        "{k} points: a point above a face"
                    );
                }
            }
        }
    }

    /// The corners of a flat 20 mm face, written to a file with a few digits, are not
    /// coplanar by up to a micron. Its triangles still bound one plane, and the plane holds every point.
    #[test]
    fn the_triangles_of_a_flat_face_that_a_file_rounded_bound_one_plane() {
        let mut pts = Vec::new();
        for x in [0.0, 20.0] {
            for y in [0.0, 20.0] {
                for z in [0.0, 20.0] {
                    pts.push(DVec3::new(x, y, z));
                }
            }
        }
        // The top corners at (20, 0) and (0, 20) a little high: the two triangles of the face
        // have offsets 8e-7 apart, forty hull tolerances (2e-8).
        for p in &mut pts {
            if p.z > 10.0 && (p.x + p.y - 20.0).abs() < 1.0 {
                p.z += 4e-7;
            }
        }
        let eps = 1e-9 * 20.0;
        let faces = super::super::hull_faces(&pts, eps).expect("the box has volume");
        let planes = super::super::distinct_planes(&faces, eps);
        assert_eq!(planes.len(), 6);
        for &(n, d) in &planes {
            for &p in &pts {
                assert!(n.dot(p) <= d + 1e-12, "a point above a plane");
            }
        }
    }

    /// The corners of a unit cube and its exact hull (twelve triangles).
    fn cube() -> (Vec<DVec3>, Vec<Face>) {
        let pts: Vec<DVec3> = (0..8_u8)
            .map(|i| DVec3::new(f64::from(i & 1), f64::from((i >> 1) & 1), f64::from(i >> 2)))
            .collect();
        let faces = exact_hull_faces(&pts, 1e-9).expect("a cube has volume");
        assert_eq!(faces.len(), 12);
        (pts, faces)
    }

    fn vertices(faces: &[Face]) -> Vec<[usize; 3]> {
        faces.iter().map(|f| f.v).collect()
    }

    /// The soundness test accepts a correct closed hull and refuses a hull with a face
    /// dropped (open edges), a point 100 tolerances above a face, and a duplicated face.
    #[test]
    fn the_soundness_checks_accept_a_hull_and_refuse_each_way_it_can_be_wrong() {
        let eps = 1e-9;
        let (pts, faces) = cube();
        assert!(is_closed_surface(&faces));
        assert!(float_hull_is_sound(&pts, &faces, eps));

        let mut dropped = exact_hull_faces(&pts, eps).expect("volume");
        dropped.remove(0);
        assert!(!is_closed_surface(&dropped));
        assert!(!float_hull_is_sound(&pts, &dropped, eps));

        let mut above = pts.clone();
        above.push(faces[0].n * 100.0_f64.mul_add(eps, faces[0].d));
        assert!(
            !float_hull_is_sound(&above, &faces, eps),
            "a point 100 tolerances above a face"
        );
        let mut near = pts.clone();
        near.push(faces[0].n * 5.0_f64.mul_add(eps, faces[0].d));
        assert!(
            float_hull_is_sound(&near, &faces, eps),
            "within the slack of 10 tolerances"
        );

        let mut doubled = exact_hull_faces(&pts, eps).expect("volume");
        let [a, b, c] = doubled[0].v;
        doubled.push(Face::new(&pts, a, b, c));
        assert!(!is_closed_surface(&doubled));
        assert!(!float_hull_is_sound(&pts, &doubled, eps));
    }

    /// `hull_faces` ends in `float_or_exact`: an unsound float hull (an open one, or one
    /// with a point above a face) gives the exact hull, and a sound one is kept as it is. Fails
    /// if the soundness condition is removed from that decision.
    #[test]
    fn an_unsound_float_hull_is_replaced_by_the_exact_hull() {
        let eps = 1e-9;
        let (pts, faces) = cube();
        let exact = vertices(&faces);

        let mut open = exact_hull_faces(&pts, eps).expect("volume");
        open.remove(0);
        let rebuilt = super::super::faces::float_or_exact(&pts, eps, open).expect("volume");
        assert_eq!(vertices(&rebuilt), exact);

        // A float hull that missed a corner: the cube's hull of seven corners, offered for
        // all eight.
        let seven = exact_hull_faces(&pts[..7], eps).expect("volume");
        let rebuilt = super::super::faces::float_or_exact(&pts, eps, seven).expect("volume");
        assert_eq!(vertices(&rebuilt), exact);

        let kept = super::super::faces::float_or_exact(
            &pts,
            eps,
            exact_hull_faces(&pts, eps).expect("volume"),
        )
        .expect("volume");
        assert_eq!(vertices(&kept), exact);
    }

    #[test]
    fn the_exact_hull_of_a_stuck_outline_is_closed_and_holds_every_point() {
        let pts = stuck_points();
        assert!(pts.len() > 300, "the fixture has {} points", pts.len());
        let faces = exact_hull_faces(&pts, 1e-9).expect("the outline has volume");
        // A triangulated convex hull of n points has at most 2n - 4 faces.
        assert!(faces.len() <= 2 * pts.len() - 4, "{} faces", faces.len());
        // Closed: every directed edge has its reverse exactly once.
        let edges: Vec<(usize, usize)> = faces.iter().flat_map(Face::edges).collect();
        for &(a, b) in &edges {
            assert_eq!(
                edges.iter().filter(|&&e| e == (b, a)).count(),
                1,
                "edge {a}-{b}"
            );
        }
        // Convex: no point is strictly outside any face.
        for face in &faces {
            for &p in &pts {
                assert_ne!(
                    orient3d(pts[face.v[0]], pts[face.v[1]], pts[face.v[2]], p),
                    Sign::Plus
                );
            }
        }
    }
}
