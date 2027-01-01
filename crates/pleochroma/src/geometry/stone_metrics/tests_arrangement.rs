//! `build_solid_mesh_and_measure` must equal `(build_solid_mesh, measure_solid)` bit for
//! bit while running ONE vertex enumeration and ONE face ring per plane.

use glam::DVec3;

use super::{
    SolidMesh, SolidMetrics, SolidStatus, build_solid_mesh, build_solid_mesh_and_measure,
    build_solid_mesh_and_measure_with_vertices, measure_solid, measure_solid_with_vertices,
    mesh::FACE_RING_CALLS,
    vertices::{FEASIBLE_VERTEX_CALLS, dedup_planes},
};
use crate::geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane};

fn bits(v: DVec3) -> [u64; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

fn halfspaces(planes: Vec<GpuFacetPlane>) -> Vec<(DVec3, f64)> {
    planes
        .into_iter()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect()
}

fn brilliant() -> Vec<(DVec3, f64)> {
    halfspaces(StandardGemCuts::standard_round_brilliant())
}

fn assert_metrics_bits(got: &SolidMetrics, want: &SolidMetrics, label: &str) {
    let f = |m: &SolidMetrics| {
        (
            [
                m.volume.to_bits(),
                m.width_axis.to_bits(),
                m.length_axis.to_bits(),
                m.width_caliper.to_bits(),
                m.length_caliper.to_bits(),
                m.total_height.to_bits(),
            ],
            [
                m.crown_height.map(f64::to_bits),
                m.pavilion_depth.map(f64::to_bits),
                m.girdle_thickness.map(f64::to_bits),
            ],
            m.vertex_count,
        )
    };
    assert_eq!(f(got), f(want), "{label}: metrics differ bitwise");
}

fn assert_mesh_bits(got: &SolidMesh, want: &SolidMesh, label: &str) {
    let pos = |v: &[DVec3]| v.iter().map(|&p| bits(p)).collect::<Vec<_>>();
    assert_eq!(
        pos(&got.positions),
        pos(&want.positions),
        "{label}: positions"
    );
    assert_eq!(pos(&got.normals), pos(&want.normals), "{label}: normals");
    assert_eq!(got.facet_id, want.facet_id, "{label}: facet_id");
    assert_eq!(got.indices, want.indices, "{label}: indices");
    assert_eq!(got.rings.len(), want.rings.len(), "{label}: ring count");
    for ((gi, gr), (wi, wr)) in got.rings.iter().zip(&want.rings) {
        assert_eq!(gi, wi, "{label}: ring owner");
        assert_eq!(pos(gr), pos(wr), "{label}: ring {gi}");
    }
    assert!(got.piece_normals.is_none() && want.piece_normals.is_none());
    assert!(got.edge_visible.is_none() && want.edge_visible.is_none());
}

fn assert_status_bits(got: &SolidStatus, want: &SolidStatus, label: &str) {
    match (got, want) {
        (SolidStatus::Closed(g), SolidStatus::Closed(w)) => assert_mesh_bits(g, w, label),
        (SolidStatus::Unbounded { escaping: g }, SolidStatus::Unbounded { escaping: w }) => {
            assert_eq!(g, w, "{label}: escaping planes");
        }
        (
            SolidStatus::Degenerate {
                vertex_count: gc,
                volume: gv,
            },
            SolidStatus::Degenerate {
                vertex_count: wc,
                volume: wv,
            },
        ) => {
            assert_eq!(gc, wc, "{label}: degenerate vertex count");
            assert_eq!(
                gv.map(f64::to_bits),
                wv.map(f64::to_bits),
                "{label}: degenerate volume"
            );
        }
        (g, w) => panic!("{label}: status variants differ: combined {g:?} vs separate {w:?}"),
    }
}

/// The combined calls against the separate ones, both entry points, bit for bit.
fn assert_combined_matches_separate(planes: &[(DVec3, f64)], label: &str) {
    let want_status = build_solid_mesh(planes);
    let want_metrics = measure_solid(planes);
    let want_with_vertices = measure_solid_with_vertices(planes);

    let (status, metrics) = build_solid_mesh_and_measure(planes);
    assert_status_bits(&status, &want_status, label);
    match (&metrics, &want_metrics) {
        (Some(g), Some(w)) => assert_metrics_bits(g, w, label),
        (None, None) => {}
        (g, w) => panic!("{label}: metrics presence differs: {g:?} vs {w:?}"),
    }

    let (status, with_vertices) = build_solid_mesh_and_measure_with_vertices(planes);
    assert_status_bits(&status, &want_status, label);
    match (&with_vertices, &want_with_vertices) {
        (Some((gm, gv)), Some((wm, wv))) => {
            assert_metrics_bits(gm, wm, label);
            let vb = |v: &[DVec3]| v.iter().map(|&p| bits(p)).collect::<Vec<_>>();
            assert_eq!(vb(gv), vb(wv), "{label}: vertices");
        }
        (None, None) => {}
        _ => panic!("{label}: vertex-measure presence differs"),
    }
}

fn scaled(planes: &[(DVec3, f64)], k: f64) -> Vec<(DVec3, f64)> {
    planes.iter().map(|&(n, m)| (n, m * k)).collect()
}

fn unit_box(y_half: f64) -> Vec<(DVec3, f64)> {
    vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, y_half),
        (DVec3::NEG_Y, y_half),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ]
}

#[test]
fn combined_matches_separate_on_the_standard_cuts() {
    assert_combined_matches_separate(&brilliant(), "round brilliant");
    assert_combined_matches_separate(&halfspaces(StandardGemCuts::emerald_cut()), "emerald cut");
}

#[test]
fn combined_matches_separate_with_duplicate_and_coplanar_planes() {
    let base = brilliant();
    for i in [0, 7, base.len() - 1] {
        let mut doubled = base.clone();
        doubled.push(base[i]);
        assert_combined_matches_separate(&doubled, &format!("brilliant + duplicate of {i}"));
    }
    let mut boxed = unit_box(0.6);
    boxed.insert(1, boxed[0]);
    assert_combined_matches_separate(&boxed, "box with a duplicated +X");
}

#[test]
fn combined_matches_separate_at_other_scales() {
    let base = brilliant();
    for k in [128.0, 0.013] {
        assert_combined_matches_separate(&scaled(&base, k), &format!("brilliant scaled by {k}"));
    }
}

#[test]
fn combined_matches_separate_on_unbounded_and_degenerate_sets() {
    let mut open = unit_box(0.6);
    open.remove(2); // no +Y closing plane
    assert_combined_matches_separate(&open, "unbounded: missing closing plane");

    // Every plane through the origin: bounded, one vertex.
    let point: Vec<(DVec3, f64)> = unit_box(0.6).iter().map(|&(n, _)| (n, 0.0)).collect();
    assert_combined_matches_separate(&point, "degenerate: single vertex");

    // Four vertices, zero volume.
    assert_combined_matches_separate(&unit_box(0.0), "degenerate: zero volume");
}

#[test]
fn combined_matches_separate_on_near_tolerance_slivers() {
    for y_half in [1.0e-6, 1.0e-5, 1.25e-5, 4.0e-5] {
        assert_combined_matches_separate(&unit_box(y_half), &format!("sliver slab {y_half}"));
    }
}

/// Two parallel planes whose offsets differ by more than the exact-repeat threshold
/// of `dedup_planes` and by less than the face tolerance both collected the same ring, so
/// the measured volume counted the face twice (5.6 for the 4.8 box) and the mesh carried
/// two coincident +X faces. They are one plane now, the smaller offset binding.
#[test]
fn parallel_planes_closer_than_the_face_tolerance_own_one_face() {
    use super::mesh_volume;
    let want = 4.8;
    for outer in [1.0 + 5e-9, 1.0 + 5e-6, 1.0 + 1.5e-5] {
        for first in [true, false] {
            let mut planes = unit_box(0.6);
            if first {
                planes.insert(0, (DVec3::X, outer));
            } else {
                planes.push((DVec3::X, outer));
            }
            let label = format!("outer +X at {outer}, first {first}");
            let metrics = measure_solid(&planes).unwrap_or_else(|| panic!("{label}: no metrics"));
            assert!(
                ((metrics.volume - want) / want).abs() < 1e-6,
                "{label}: measured volume {}",
                metrics.volume
            );
            let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
                panic!("{label}: the mesh is not closed");
            };
            assert_eq!(mesh.rings.len(), 6, "{label}: one face per box side");
            assert!(
                ((mesh_volume(&mesh) - want) / want).abs() < 1e-6,
                "{label}: mesh volume {}",
                mesh_volume(&mesh)
            );
        }
    }
}

fn counted<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    FEASIBLE_VERTEX_CALLS.with(|c| c.set(0));
    FACE_RING_CALLS.with(|c| c.set(0));
    let result = f();
    (
        result,
        FEASIBLE_VERTEX_CALLS.with(std::cell::Cell::get),
        FACE_RING_CALLS.with(std::cell::Cell::get),
    )
}

#[test]
fn combined_builds_one_arrangement_and_one_ring_per_plane() {
    let planes = brilliant();
    let deduped = dedup_planes(&planes).len();
    let ((status, metrics), enumerations, rings) =
        counted(|| build_solid_mesh_and_measure(&planes));
    assert!(matches!(status, SolidStatus::Closed(_)));
    assert!(metrics.is_some());
    assert_eq!(enumerations, 1, "one vertex enumeration");
    assert_eq!(rings, deduped, "one face ring per deduplicated plane");
}

#[test]
fn owned_combined_keeps_the_coincident_table_and_measures_one_arrangement() {
    let mut planes = scaled(&unit_box(0.75), 8.0);
    planes.push(planes[2]); // Plane 6 is the table cut, coincident with preform wall 2.
    let expected_mesh = super::build_solid_mesh_owned(&planes, 6);
    let (expected_metrics, expected_vertices) =
        measure_solid_with_vertices(&planes).expect("a closed box");

    let ((status, measured), enumerations, rings) =
        counted(|| super::build_solid_mesh_and_measure_with_vertices_owned(&planes, 6));
    assert_eq!(enumerations, 1);
    assert_eq!(rings, 6);
    assert_status_bits(&status, &expected_mesh, "coincident table");
    let SolidStatus::Closed(mesh) = status else {
        panic!("missing box mesh");
    };
    let (owner, _) = mesh
        .rings
        .iter()
        .find(|(_, ring)| ring.iter().all(|v| v.y == 6.0))
        .expect("top face");
    assert_eq!(*owner, 6);
    assert!(mesh.facet_id.contains(&6));
    assert!(!mesh.facet_id.contains(&2));
    let (metrics, vertices) = measured.expect("a measurable box");
    assert_metrics_bits(&metrics, &expected_metrics, "coincident table");
    assert_eq!(
        vertices.into_iter().map(bits).collect::<Vec<_>>(),
        expected_vertices.into_iter().map(bits).collect::<Vec<_>>()
    );
}

#[test]
fn owned_combined_reports_incomplete_without_measures_above_the_plane_limit() {
    let mut planes = unit_box(1.0);
    planes.resize(crate::geometry::brep::MAX_PLANES + 1, planes[2]);
    assert!(matches!(
        super::build_solid_mesh_and_measure_with_vertices_owned(&planes, 6),
        (
            SolidStatus::Incomplete {
                reason: super::SolidIncompleteReason::ResourceLimit
            },
            None
        )
    ));
}

#[test]
fn solid_build_probe_counts_repeated_work_only_for_the_selected_planes() {
    use crate::geometry::tool::ToolPrimitive;
    use glam::Vec3;

    let planes = unit_box(1.0);
    let tools = [ToolPrimitive::cylinder(Vec3::Y, Vec3::Z, 0.5, 1.5)];
    let ((), counts) = super::count_solid_builds(&planes, || {
        // Equal plane count and normals, different offsets.
        let (other, measured) = build_solid_mesh_and_measure(&unit_box(0.75));
        assert!(matches!(other, SolidStatus::Closed(_)));
        assert!(measured.is_some());

        let (status, metrics) = build_solid_mesh_and_measure(&planes);
        let SolidStatus::Closed(flat) = status else {
            panic!("missing flat box");
        };
        assert_eq!(measure_solid(&planes), metrics);
        let first = super::build_solid_mesh_geom_from_flat(&planes, &tools, &flat);
        let second = super::build_solid_mesh_geom(&planes, &tools);
        let (SolidStatus::Closed(a), SolidStatus::Closed(b)) = (first, second) else {
            panic!("missing carved box");
        };
        assert_eq!(a, b);
        // A separate weight calculation would measure a third time.
        assert!(super::mesh_volume(&a) > 0.0);
    });
    assert_eq!(
        counts,
        super::SolidBuildCounts {
            arrangements: 3,
            meshes: 2,
            measurements: 2,
            carves: 2,
            volumes: 3,
        }
    );
}

#[test]
fn from_flat_reuses_the_carved_volume_and_only_reports_closed_volumes() {
    use crate::geometry::tool::ToolPrimitive;
    use glam::Vec3;

    let planes = unit_box(1.0);
    let SolidStatus::Closed(flat) = build_solid_mesh(&planes) else {
        panic!("missing flat box");
    };
    let tools = [ToolPrimitive::cylinder(Vec3::Y, Vec3::Z, 0.5, 1.5)];
    let ((status, volume), counts) = super::count_solid_builds(&planes, || {
        super::build_solid_mesh_geom_from_flat_with_volume(&planes, &tools, &flat)
    });
    let SolidStatus::Closed(carved) = status else {
        panic!("missing carved box");
    };
    assert_eq!(
        counts,
        super::SolidBuildCounts {
            carves: 1,
            volumes: 1,
            ..super::SolidBuildCounts::default()
        }
    );
    let SolidStatus::Closed(reference) =
        super::build_solid_mesh_geom_from_flat(&planes, &tools, &flat)
    else {
        panic!("missing reference carve");
    };
    assert_eq!(carved, reference);
    assert_eq!(
        volume.map(f64::to_bits),
        Some(super::mesh_volume(&reference).to_bits())
    );

    let (unchanged, volume) =
        super::build_solid_mesh_geom_from_flat_with_volume(&planes, &[], &flat);
    assert_eq!(volume, Some(8.0));
    assert!(matches!(unchanged, SolidStatus::Closed(mesh) if mesh == flat));

    let full_cut = [ToolPrimitive::cylinder(Vec3::ZERO, Vec3::Z, 4.0, 4.0)];
    let removed = super::build_solid_mesh_geom_from_flat_with_volume(&planes, &full_cut, &flat);
    assert!(matches!(removed, (SolidStatus::Degenerate { .. }, None)));
}

#[test]
fn the_mesh_alone_builds_one_ring_per_plane() {
    let planes = brilliant();
    let deduped = dedup_planes(&planes).len();
    let (status, enumerations, rings) = counted(|| build_solid_mesh(&planes));
    assert!(matches!(status, SolidStatus::Closed(_)));
    assert_eq!(enumerations, 1);
    assert_eq!(
        rings, deduped,
        "the volume and the triangulation share each ring"
    );
}

/// A roof whose ridge `(0.5, 0.75)` lies in the table: the walls `+-x` and `+-z`, the floor,
/// the table `y <= 0.75`, a 45 degree facet (`x + y = 1.25`) and a 30 degree facet of mast
/// `left` that meets it at the ridge when `left` is [`RIDGE_MAST`].
fn ridge_in_the_table(left: f64) -> Vec<(DVec3, f64)> {
    let tiny = 6.123_233_995_736_766e-17;
    vec![
        (DVec3::new(1.0, tiny, -2.449_293_598_294_706_4e-16), 1.0),
        (DVec3::new(-1.0, tiny, 1.224_646_799_147_353_2e-16), 1.0),
        (DVec3::new(tiny, tiny, 1.0), 0.75),
        (DVec3::new(-1.836_970_198_721_029_7e-16, tiny, -1.0), 0.75),
        (DVec3::new(0.0, -1.0, 0.0), 0.625),
        (DVec3::new(0.0, 1.0, 0.0), 0.75),
        (
            DVec3::new(
                std::f64::consts::FRAC_1_SQRT_2.next_down(),
                std::f64::consts::FRAC_1_SQRT_2,
                -1.731_912_112_470_986_3e-16,
            ),
            0.883_883_476_483_184_4,
        ),
        (
            DVec3::new(
                -0.499_999_999_999_999_94,
                0.866_025_403_784_438_7,
                6.123_233_995_736_765e-17,
            ),
            left,
        ),
    ]
}

const RIDGE_MAST: f64 = 0.399_519_052_838_328_95;
const RIDGE_VOLUME: f64 = 2.963_221_420_742_506_5;

fn assert_ridge_volume(planes: &[(DVec3, f64)], label: &str) {
    let volume = measure_solid(planes).expect(label).volume;
    assert!(
        (volume - RIDGE_VOLUME).abs() <= 1e-12 * RIDGE_VOLUME,
        "{label}: volume {volume}"
    );
    assert!(
        matches!(build_solid_mesh(planes), SolidStatus::Closed(_)),
        "{label}: closed mesh"
    );
    assert_combined_matches_separate(planes, label);
}

/// A table that touches the roof only along its ridge, within a few ulp of the mast, leaves
/// the stone closed. Fails when the table's ulp-wide sliver at one end of the ridge keeps the
/// faces beside it from pairing.
#[test]
fn a_plane_touching_only_the_ridge_leaves_the_stone_closed() {
    for ulps in -8_i64..=8 {
        let bits = RIDGE_MAST
            .to_bits()
            .checked_add_signed(ulps)
            .expect("a positive mast");
        let planes = ridge_in_the_table(f64::from_bits(bits));
        assert_ridge_volume(&planes, &format!("{ulps} ulp"));
    }
}

/// The same planes without the `-z` wall stay unbounded.
#[test]
fn a_ridge_stone_without_a_wall_is_still_unbounded() {
    let mut planes = ridge_in_the_table(RIDGE_MAST.next_up());
    planes.remove(3);
    assert!(measure_solid(&planes).is_none());
    assert!(matches!(
        build_solid_mesh(&planes),
        SolidStatus::Unbounded { .. }
    ));
    assert_combined_matches_separate(&planes, "missing wall");
}

/// A table 1e-9 below the ridge owns a narrow face, and keeps it.
#[test]
fn a_narrow_table_below_the_ridge_keeps_its_face() {
    let mut planes = ridge_in_the_table(RIDGE_MAST);
    planes[5].1 -= 1e-9;
    assert_ridge_volume(&planes, "narrow table");
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("narrow table: closed mesh");
    };
    assert!(mesh.rings.iter().any(|(id, _)| *id == 5), "the table face");
}

#[test]
fn separate_calls_enumerate_twice() {
    let planes = brilliant();
    let deduped = dedup_planes(&planes).len();
    let (_, enumerations, rings) = counted(|| {
        let mesh = build_solid_mesh(&planes);
        let metrics = measure_solid(&planes);
        (mesh, metrics)
    });
    assert_eq!(enumerations, 2);
    assert_eq!(rings, 2 * deduped);
}
