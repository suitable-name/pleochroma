//! B-Rep reconstruction tests (`geometry::brep::GemPolyhedron::from_planes`).
//!
//! They cover topology checks via Euler's formula and exact counts for a hand-verifiable cube,
//! degenerate-input rejection, and the `reconstruct_validated_brep` fallback
//! behaviour.

use glam::Vec3;
use pleochroma::{
    FacetSpec,
    geometry::{
        brep::{BrepError, GemPolyhedron},
        cuts::StandardGemCuts,
        plane::GpuFacetPlane,
    },
};

use crate::fixtures::assert_euler_formula;

// ---------------------------------------------------------------------------
// B-Rep reconstruction (`geometry::brep::GemPolyhedron::from_planes`).
//
// `from_planes` enumerates the primal plane arrangement (the same deterministic walk
// `stone_metrics` uses), welds the solutions where more than three planes meet into one
// vertex, and orders each facet ring canonically, so the output is byte-identical per call.
//
// These tests check Euler's formula, exact counts for a cube, degenerate-input rejection
// and the `reconstruct_validated_brep` fallbacks. Determinism, scale and validation unit
// tests live in `src/geometry/brep/tests.rs`.
// ---------------------------------------------------------------------------

/// A cube built from six axis-aligned half-space planes, trivially checkable by hand:
/// 8 vertices, 12 edges, 6 faces, volume 8 (side length 2), surface area 24.
fn axis_aligned_cube_planes() -> Vec<GpuFacetPlane> {
    vec![
        plane(Vec3::new(1.0, 0.0, 0.0), -1.0),
        plane(Vec3::new(-1.0, 0.0, 0.0), -1.0),
        plane(Vec3::new(0.0, 1.0, 0.0), -1.0),
        plane(Vec3::new(0.0, -1.0, 0.0), -1.0),
        plane(Vec3::new(0.0, 0.0, 1.0), -1.0),
        plane(Vec3::new(0.0, 0.0, -1.0), -1.0),
    ]
}

/// A fixed test plane through the public typed entry.
fn plane(normal: Vec3, d: f32) -> GpuFacetPlane {
    GpuFacetPlane::try_new(normal, d).expect("a valid test plane")
}

#[test]
fn brep_cube_reconstructs_exact_topology() {
    let hull = GemPolyhedron::from_planes(axis_aligned_cube_planes())
        .expect("a cube's 6 planes must reconstruct");

    let (v, e, f) = assert_euler_formula(&hull);
    assert_eq!(v, 8, "cube must have exactly 8 vertices");
    assert_eq!(e, 12, "cube must have exactly 12 edges");
    assert_eq!(f, 6, "cube must have exactly 6 faces");

    assert!(
        hull.untouched_planes().is_empty(),
        "every one of the cube's 6 planes must be touched by a facet, got untouched: {:?}",
        hull.untouched_planes()
    );

    assert!(
        (hull.volume() - 8.0).abs() < 1e-3,
        "side-2 cube must have volume 8, got {}",
        hull.volume()
    );

    let total_area: f32 = hull.facet_areas().iter().sum();
    assert!(
        (total_area - 24.0).abs() < 1e-3,
        "side-2 cube must have total surface area 24 (6 faces x 4), got {total_area}"
    );
    for area in hull.facet_areas() {
        assert!(
            (area - 4.0).abs() < 1e-3,
            "each cube face must have area 4, got {area}"
        );
    }

    let girdle = hull.girdle_outline();
    assert_eq!(
        girdle.len(),
        4,
        "a cube's top-down silhouette is its own 4-cornered square, got {} points",
        girdle.len()
    );
}

#[test]
fn brep_standard_round_brilliant_reconstructs_valid_closed_solid() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_count = planes.len();
    let hull = GemPolyhedron::from_planes(planes)
        .expect("standard_round_brilliant()'s planes must reconstruct into a valid solid");

    let (vertices, edges, facets) = assert_euler_formula(&hull);
    assert_eq!(
        facets, plane_count,
        "every one of the {plane_count} SRB planes should surface as its own facet"
    );
    assert!(
        vertices > 0 && edges > 0,
        "expected a non-trivial mesh, got V={vertices} E={edges}"
    );

    assert!(
        hull.untouched_planes().is_empty(),
        "every plane in the reference standard_round_brilliant() cut should be touched by a facet; untouched: {:?}",
        hull.untouched_planes()
    );

    assert!(
        hull.volume().is_finite() && hull.volume() > 0.0,
        "reconstructed volume must be finite and positive, got {}",
        hull.volume()
    );

    let girdle = hull.girdle_outline();
    assert!(
        girdle.len() >= 8,
        "SRB's girdle outline should trace a many-sided polygon, got only {} points",
        girdle.len()
    );

    // Every outline point lies between the girdle's inscribed radius (1) and its
    // circumradius (1 / cos(PI/16)), and the loop is convex and counter-clockwise.
    let outer = 1.0 / (std::f32::consts::PI / 16.0).cos();
    for p in &girdle {
        let radius = p.x.hypot(p.z);
        assert!(
            (1.0 - 1e-5..=outer + 1e-5).contains(&radius),
            "outline point {p:?} has xz radius {radius}, outside [1, {outer}]"
        );
    }
    let count = girdle.len();
    for (i, &first) in girdle.iter().enumerate() {
        let (second, third) = (girdle[(i + 1) % count], girdle[(i + 2) % count]);
        let forward = (second.x - first.x) * (third.z - second.z);
        let cross = (second.z - first.z).mul_add(-(third.x - second.x), forward);
        assert!(
            cross > 0.0,
            "girdle outline must be convex and counter-clockwise; turn at point {} is {cross}",
            (i + 1) % count
        );
    }
}

#[test]
fn brep_emerald_cut_reconstructs_valid_closed_solid_with_all_planes_touched() {
    let planes = StandardGemCuts::emerald_cut();
    let hull = GemPolyhedron::from_planes(planes)
        .expect("emerald_cut()'s planes must reconstruct into a valid solid");

    assert_euler_formula(&hull);
    assert!(
        hull.volume().is_finite() && hull.volume() > 0.0,
        "reconstructed volume must be finite and positive, got {}",
        hull.volume()
    );

    // Each tier offset in emerald_cut() derives from one shared profile (girdle band, crown
    // and pavilion crease rings, girdle radii), so each crease line lies inside the region
    // its neighbours bound: every plane contributes a facet and none is redundant.
    let untouched = hull.untouched_planes();
    assert!(
        untouched.is_empty(),
        "emerald_cut()'s planes should all be touched by the reconstructed hull; \
         untouched: {untouched:?}"
    );

    // The correct 34-plane emerald cut has 48 vertices and volume ~1.8307. Planes meant to
    // meet at one point must do so to full f32 precision: rounded literals leave them
    // ~1.5e-4 apart, outside the weld radius (`VERTEX_WELD_EPS_REL`, 1e-4 of the solid's
    // radius), which gives 60 vertices with the same volume.
    assert_eq!(
        hull.vertices.len(),
        48,
        "emerald_cut() should reconstruct to exactly 48 vertices; a higher count here \
         (e.g. 60) means intended-coincident meet points drifted outside the weld radius \
         (VERTEX_WELD_EPS_REL) again, most likely because a tier offset went back to \
         being a rounded literal instead of being derived from the shared profile"
    );
    let volume = hull.volume();
    assert!(
        (volume - 1.8307).abs() < 0.001,
        "emerald_cut() volume drifted from the expected ~1.8307, got {volume}"
    );
}

#[test]
fn brep_rejects_fewer_than_four_planes() {
    let planes = vec![
        plane(Vec3::new(1.0, 0.0, 0.0), -1.0),
        plane(Vec3::new(0.0, 1.0, 0.0), -1.0),
        plane(Vec3::new(0.0, 0.0, 1.0), -1.0),
    ];
    let err =
        GemPolyhedron::from_planes(planes).expect_err("3 planes cannot bound a finite 3D solid");
    assert!(
        matches!(err, BrepError::TooFewPlanes { count: 3 }),
        "expected TooFewPlanes {{ count: 3 }}, got: {err:?}"
    );
}

#[test]
fn brep_rejects_nonnegative_offset() {
    let mut planes = axis_aligned_cube_planes();
    planes[0] = plane(Vec3::new(1.0, 0.0, 0.0), 1.0); // d >= 0
    let err = GemPolyhedron::from_planes(planes)
        .expect_err("a plane with d >= 0 does not contain the origin");
    assert!(
        matches!(err, BrepError::NonNegativeOffset { .. }),
        "expected NonNegativeOffset, got: {err:?}"
    );
    assert!(
        err.to_string().contains("negative"),
        "error should explain the d < 0 requirement, got: {err}"
    );
}

#[test]
fn brep_rejects_coincident_planes() {
    let mut planes = axis_aligned_cube_planes();
    planes[1] = plane(Vec3::new(1.0, 0.0, 0.0), -1.0); // duplicate of planes[0]
    let err =
        GemPolyhedron::from_planes(planes).expect_err("two identical half-spaces must be rejected");
    assert!(
        matches!(err, BrepError::CoincidentPlanes { .. }),
        "expected CoincidentPlanes, got: {err:?}"
    );
    assert!(
        err.to_string().contains("coincident"),
        "error should call out the coincident planes, got: {err}"
    );
}

#[test]
fn brep_rejects_unbounded_region() {
    // A cube missing its +Z face is an infinite prism, not a finite solid -- even
    // though the origin is still a strict interior point of every *individual*
    // remaining half-space.
    let mut planes = axis_aligned_cube_planes();
    planes.remove(4); // the (0,0,1) face
    let err = GemPolyhedron::from_planes(planes)
        .expect_err("5 planes open on one side cannot bound a finite solid");
    // The escaping vertices are the four side planes meeting the blank box's +Z
    // face; the smallest of them is +X, index 0.
    assert_eq!(
        err,
        BrepError::UnboundedRegion { plane: Some(0) },
        "expected UnboundedRegion naming plane 0, got: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("unbounded") || text.contains("finite region"),
        "error should explain the region is unbounded, got: {text}"
    );
}

#[test]
fn brep_rejects_ill_conditioned_near_parallel_triple() {
    // Add a seventh plane tilted 5e-7 rad off the +Y face about the Z axis, through
    // the +Y face's centre line x = 0: `5e-7 x + y <= 1`. The solid stays the bounded unit
    // cube, and the planes are not coincident (their dual points differ by 5e-7 relative,
    // above the 1e-7 coincidence threshold). But the new plane meets +Y and +/-Z at
    // (0, 1, +/-1) with |det| = 5e-7, below the 1e-6 conditioning threshold, and no
    // better-conditioned triple meets there: the vertex cannot be trusted, so the
    // reconstruction must return a descriptive error rather than a malformed mesh.
    let mut planes = axis_aligned_cube_planes();
    planes.push(plane(Vec3::new(5e-7, 1.0, 0.0), -1.0));
    let err = GemPolyhedron::from_planes(planes).expect_err(
        "a near-parallel facet triple must be rejected rather than produce a malformed mesh",
    );
    // Vertices are ordered by incident set, so the first ill-conditioned one is the
    // (+Y, +Z, new) vertex; the payload is the same on every call.
    assert!(
        matches!(err, BrepError::IllConditionedTriple { a: 2, b: 4, c: 6, det } if det.abs() < 1e-6),
        "expected IllConditionedTriple {{ a: 2, b: 4, c: 6 }}, got: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("near-parallel") || text.contains("ill-conditioned"),
        "expected the ill-conditioning to be called out, got: {text}"
    );
}

/// The sweep asserts the exact plane count (10) per row, so a silent fallback to the
/// round brilliant fails it.
#[test]
fn standard_gem_cut_generators_always_satisfy_from_planes_d_negative_precondition() {
    // `from_planes` requires every plane's d < 0 (so the origin lies strictly inside
    // every half-space). Verify this actually holds for both hand-built reference
    // cuts and for from_database_angles() over the taper range (5..88 degrees), the flat
    // branches (below 5 and from 88 degrees up) and the negative (pavilion) angles of each.
    for p in StandardGemCuts::standard_round_brilliant() {
        assert!(
            p.d < 0.0,
            "standard_round_brilliant() produced a plane with d = {} >= 0",
            p.d
        );
    }
    for p in StandardGemCuts::emerald_cut() {
        assert!(
            p.d < 0.0,
            "emerald_cut() produced a plane with d = {} >= 0",
            p.d
        );
    }

    // 5.5, 9.2, 12.9, ... stepping by 3.7 degrees, staying inside the (5, 88) taper
    // range that `from_database_angles` uses its proportional formula for.
    // 23 steps: 5.5 + 22 * 3.7 = 86.9 is the last value below 88.
    let steps = 23u32;
    let mut sweep: Vec<f32> = (0..steps)
        .map(|step| 3.7f32.mul_add(step as f32, 5.5))
        .collect();
    let negated: Vec<f32> = sweep.iter().map(|a| -a).collect();
    sweep.extend(negated);
    // The flat branches (below 5 degrees, 88 degrees and up) and the girdle rows, both signs.
    sweep.extend([0.0, 2.0, -2.0, 4.9, -4.9, 88.0, -88.0, 90.0, -90.0, 120.0]);
    for angle_deg in sweep {
        for (facet_prefix, notes) in [("C1", ""), ("P1", "")] {
            let angles = vec![FacetSpec {
                facet: facet_prefix.into(),
                angle: format!("{angle_deg:.2}\u{b0}"),
                index: "0".into(),
                notes: notes.into(),
            }];
            // from_database_angles() bails out to standard_round_brilliant() below 4
            // planes, which would defeat the point of this check -- pad with three filler
            // rows of three indices each (classified by position) so the row under test
            // survives unchanged.
            let mut rows = angles;
            rows.extend((0..3).map(|i| FacetSpec {
                facet: format!("filler{i}"),
                angle: format!("{angle_deg:.2}\u{b0}"),
                index: "1,2,3".into(),
                notes: String::new(),
            }));
            let planes = StandardGemCuts::from_database_angles(&rows, 96);
            // One plane for the row under test and nine for the fillers; a silent fallback
            // to the round brilliant would have a different count.
            assert_eq!(
                planes.len(),
                10,
                "from_database_angles() at angle {angle_deg} deg gave the wrong plane count"
            );
            for p in &planes {
                assert!(
                    p.d < 0.0,
                    "from_database_angles() at angle {angle_deg} deg produced a plane with d = {} >= 0",
                    p.d
                );
            }
        }
    }
}

#[test]
fn reconstruct_validated_brep_falls_back_to_srb_on_empty_schedule() {
    let srb_hull = GemPolyhedron::from_planes(StandardGemCuts::standard_round_brilliant()).unwrap();
    let hull = StandardGemCuts::reconstruct_validated_brep(&[], 96);
    assert_eq!(
        hull.facet_planes.len(),
        srb_hull.facet_planes.len(),
        "empty schedule should fall back to standard_round_brilliant()"
    );
    assert_euler_formula(&hull);
}

/// One single-facet row per facet of the 8-fold bipyramid: 8 crown, then 8 pavilion, all at
/// 40 degrees. The same planes as the two 8-facet rows of the well-formed schedule below.
fn bipyramid_rows() -> Vec<FacetSpec> {
    ["C1", "P1"]
        .into_iter()
        .flat_map(|facet| {
            (0..8).map(move |i| FacetSpec {
                facet: facet.into(),
                angle: "40.00\u{b0}".into(),
                index: format!("{}", i * 12),
                notes: String::new(),
            })
        })
        .collect()
}

/// Rows whose angle does not parse are dropped, and the round
/// brilliant replaces the design only when their number is over a tenth of all rows. The
/// sixteen valid rows stay unchanged; 0, 1 (the tenth of 17 rows, rounded down) and 2 (over the
/// tenth of 18) bad rows are added. Fails when the threshold is off (the run with two bad rows
/// then keeps the design) or one too low (the run with one then falls back).
#[test]
fn reconstruct_validated_brep_replaces_the_design_only_over_the_unparseable_threshold() {
    let srb_planes = GemPolyhedron::from_planes(StandardGemCuts::standard_round_brilliant())
        .unwrap()
        .facet_planes;
    let valid = bipyramid_rows();
    let reference = StandardGemCuts::reconstruct_validated_brep(&valid, 96);
    let (vertices, _, facets) = assert_euler_formula(&reference);
    assert_eq!((vertices, facets), (10, 16), "a closed 8-fold bipyramid");
    assert_eq!(reference.untouched_planes(), [] as [usize; 0]);
    assert_ne!(reference.facet_planes, srb_planes);

    for (bad, falls_back) in [(0, false), (1, false), (2, true)] {
        let mut rows = valid.clone();
        rows.extend((0..bad).map(|_| FacetSpec {
            facet: "C9".into(),
            angle: "not-a-number".into(),
            index: "6".into(),
            notes: String::new(),
        }));
        let hull = StandardGemCuts::reconstruct_validated_brep(&rows, 96);
        let expected = if falls_back {
            &srb_planes
        } else {
            &reference.facet_planes
        };
        assert_eq!(
            &hull.facet_planes,
            expected,
            "{bad} bad rows of {}",
            rows.len()
        );
        assert_euler_formula(&hull);
    }
}

/// Rows that all parse but bound no solid (a crown with no pavilion) give the
/// round brilliant through the geometry gate, not through the unparseable rule.
#[test]
fn reconstruct_validated_brep_falls_back_on_a_design_that_bounds_no_solid() {
    let crown_only = bipyramid_rows()[..8].to_vec();
    assert_eq!(
        StandardGemCuts::from_database_angles(&crown_only, 96).len(),
        8,
        "every row parses"
    );
    let hull = StandardGemCuts::reconstruct_validated_brep(&crown_only, 96);
    let srb_hull = GemPolyhedron::from_planes(StandardGemCuts::standard_round_brilliant()).unwrap();
    assert_eq!(hull.facet_planes, srb_hull.facet_planes);
    assert_euler_formula(&hull);
}

#[test]
fn reconstruct_validated_brep_uses_the_real_reconstruction_when_well_formed() {
    // A small, well-formed schedule -- 8 crown facets and 8 pavilion facets, evenly
    // spaced and symmetric enough to converge to a single apex at each end without
    // needing separate table/culet/girdle rows -- forms a valid, closed octagonal
    // bipyramid on its own. Its plane count (16) differs from standard_round_brilliant()'s,
    // so a pass proves the gate returned the reconstruction rather than falling back. Flat
    // Table and Culet rows would leave a plane untouched, and the gate correctly falls back.
    let angles = vec![
        FacetSpec {
            facet: "C1".into(),
            angle: "40.00\u{b0}".into(),
            index: "8 girdle facets".into(),
            notes: String::new(),
        },
        FacetSpec {
            facet: "P1".into(),
            angle: "40.00\u{b0}".into(),
            index: "8 girdle facets".into(),
            notes: String::new(),
        },
    ];
    let srb_len = StandardGemCuts::standard_round_brilliant().len();
    let hull = StandardGemCuts::reconstruct_validated_brep(&angles, 96);
    assert_ne!(
        hull.facet_planes.len(),
        srb_len,
        "a well-formed custom schedule must not silently fall back to standard_round_brilliant()"
    );
    assert_eq!(hull.facet_planes.len(), 16);
    let (v, _e, f) = assert_euler_formula(&hull);
    assert_eq!(
        v, 10,
        "an 8-fold symmetric crown+pavilion bipyramid should have 8 equatorial vertices + 2 apexes"
    );
    assert_eq!(f, 16, "all 16 facets (8 crown + 8 pavilion) should surface");
    assert!(
        hull.untouched_planes().is_empty(),
        "this hand-built schedule should not leave any plane untouched, got: {:?}",
        hull.untouched_planes()
    );
}
