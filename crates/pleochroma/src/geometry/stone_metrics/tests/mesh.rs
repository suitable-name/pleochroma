//! [`build_solid_mesh`] coverage: agreement with `measure_solid`'s volume,
//! determinism, and the `Unbounded`/`Degenerate` status variants.

pub(super) const SOURCE: &str = file!();

use glam::DVec3;

use super::{
    assert_mesh_matches_measure_solid, assert_watertight, mesh_divergence_volume,
    planes_from_asc_schedule,
};
use crate::geometry::stone_metrics::{
    SolidStatus, build_solid_mesh, build_solid_mesh_owned, measure_solid,
};

#[test]
pub(super) fn build_solid_mesh_matches_measure_solid_on_a_plain_box() {
    assert_mesh_matches_measure_solid(
        &[
            (DVec3::X, 1.0),
            (DVec3::NEG_X, 1.0),
            (DVec3::Y, 0.6),
            (DVec3::NEG_Y, 0.6),
            (DVec3::Z, 1.0),
            (DVec3::NEG_Z, 1.0),
        ],
        "plain box",
    );
}

/// A cut plane that lies in a preform wall owns the wall's face: the mesh files the face
/// under the cut plane's id, so the picker, the tint and the hover name the cut. The plain
/// builder keeps the first of the two coincident planes, the preform's, and files it there.
/// Everything else about the two meshes is identical.
#[test]
fn a_cut_plane_in_a_preform_wall_owns_the_face() {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    // Planes 0..6: the preform box. Plane 6 lies in the +X wall (a girdle at the wall);
    // plane 7 is a real chamfer cut of the +X +Y edge.
    let planes = [
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
        (DVec3::X, 1.0),
        (DVec3::new(s, s, 0.0), s * 1.4),
    ];
    let preform = 6;
    let SolidStatus::Closed(plain) = build_solid_mesh(&planes) else {
        panic!("the box closes");
    };
    let SolidStatus::Closed(owned) = build_solid_mesh_owned(&planes, preform) else {
        panic!("the box closes");
    };
    let ids = |mesh: &crate::geometry::stone_metrics::SolidMesh| -> Vec<usize> {
        let mut ids: Vec<usize> = mesh.rings.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        ids
    };
    // The plain builder: the wall's face is the preform's (id 0), the cut plane (6) has none.
    assert!(ids(&plain).contains(&0));
    assert!(!ids(&plain).contains(&6));
    // The ownership rule: the cut's (6), and the preform's id 0 is not drawn.
    assert!(
        ids(&owned).contains(&6),
        "the face carries the cut plane's id"
    );
    assert!(
        !ids(&owned).contains(&0),
        "the preform's wall id is not drawn"
    );
    // The chamfer, an ordinary cut, keeps its own id; the other walls keep theirs.
    assert!(ids(&owned).contains(&7));
    for wall in 1..6 {
        assert!(ids(&owned).contains(&wall), "wall {wall}");
    }
    // Same faces, same geometry: only the owner of the one face moved.
    assert_eq!(owned.rings.len(), plain.rings.len());
    assert_eq!(owned.positions, plain.positions);
    assert_eq!(owned.indices, plain.indices);
    let renamed: Vec<usize> = plain
        .facet_id
        .iter()
        .map(|&id| if id == 0 { 6 } else { id })
        .collect();
    assert_eq!(owned.facet_id, renamed);
    // Without a preform count the rule is the plain one.
    let SolidStatus::Closed(again) = build_solid_mesh_owned(&planes, 0) else {
        panic!("the box closes");
    };
    assert_eq!(
        again.facet_id, plain.facet_id,
        "no preform count is the plain rule"
    );
}

/// A real cut plane's offset is rounded to `f32` while the preform's wall is `f64`, so a cut
/// that lies in a wall differs from it by about `1e-8`: not an exact repeat (that test is
/// `1e-9` relative), so the pair reaches the rounded-cut alias rule and its ownership rule. The
/// cut owns the face whether its offset is above the wall's (the wall binds) or below it
/// (the cut binds), and the geometry is the plain build's.
///
/// Fails when the ownership branches of the rounded-cut alias rule are removed: the face is then
/// filed under the wall's id 0 (offset above) or follows the smaller offset alone.
#[test]
fn a_rounded_cut_plane_in_a_preform_wall_owns_the_face_through_the_near_parallel_merge() {
    // 0.67 as f32 is above 0.67 as f64; 0.7 as f32 is below 0.7 as f64.
    for (name, wall_at, cut_at) in [
        ("cut above the wall", 0.67, f64::from(0.67_f32)),
        ("cut below the wall", 0.7, f64::from(0.7_f32)),
    ] {
        let planes = [
            (DVec3::X, wall_at),
            (DVec3::NEG_X, 1.0),
            (DVec3::Y, 0.6),
            (DVec3::NEG_Y, 0.6),
            (DVec3::Z, 1.0),
            (DVec3::NEG_Z, 1.0),
            (DVec3::X, cut_at),
        ];
        assert!(
            (wall_at - cut_at).abs() > 1e-9 * wall_at,
            "{name}: beyond the exact-repeat test"
        );
        let SolidStatus::Closed(plain) = build_solid_mesh(&planes) else {
            panic!("{name}: the box closes");
        };
        let SolidStatus::Closed(owned) = build_solid_mesh_owned(&planes, 6) else {
            panic!("{name}: the box closes");
        };
        let ids: Vec<usize> = owned.rings.iter().map(|(id, _)| *id).collect();
        assert!(ids.contains(&6), "{name}: the face is the cut's: {ids:?}");
        assert!(!ids.contains(&0), "{name}: not the wall's: {ids:?}");
        assert_eq!(owned.positions, plain.positions, "{name}: same geometry");
        assert_eq!(owned.rings.len(), plain.rings.len(), "{name}: same faces");
    }
}

#[test]
pub(super) fn build_solid_mesh_matches_measure_solid_on_a_hip_roofed_block() {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    assert_mesh_matches_measure_solid(
        &[
            (DVec3::X, 1.0),
            (DVec3::NEG_X, 1.0),
            (DVec3::Z, 1.0),
            (DVec3::NEG_Z, 1.0),
            (DVec3::NEG_Y, 0.5),
            (DVec3::new(s, s, 0.0), s),
            (DVec3::new(-s, s, 0.0), s),
            (DVec3::new(0.0, s, s), s),
            (DVec3::new(0.0, s, -s), s),
        ],
        "hip-roofed block",
    );
}

/// The apex of a tessellated cone is a cluster of exact vertices closer
/// together than their rounding. Face rings chained from shared edges order the cluster the
/// same way in every face, so the swept bicone and the plain one close at every segment
/// count, with the volume of their polytope.
#[test]
pub(super) fn a_cone_apex_of_near_coincident_corners_closes_the_shell() {
    use crate::geometry::{
        stone_metrics::{TOOL_SEGMENTS, tessellate_tool},
        tool::{ToolPrimitive, ToolSweep},
    };
    let centre = glam::Vec3::new(0.2, -0.1, 0.4);
    let axis = glam::Vec3::new(0.3, -0.5, 0.8).normalize();
    let bicone = ToolPrimitive::bicone(centre, axis, 0.5, 0.6);
    for tool in [
        bicone,
        bicone.with_sweep(ToolSweep::AlongAxis, 0.35, glam::Vec3::ZERO),
    ] {
        for segments in [TOOL_SEGMENTS, 8] {
            let planes = tessellate_tool(&tool, segments);
            let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
                panic!("{tool:?} at {segments} segments must close");
            };
            assert_watertight(&mesh, "bicone");
            let measured = measure_solid(&planes)
                .expect("a closed bicone measures")
                .volume;
            assert!(measured > 0.0, "volume {measured}");
        }
    }
}

#[test]
pub(super) fn build_solid_mesh_matches_measure_solid_on_a_real_schedule() {
    let Some(bench) = bench_design() else {
        return;
    };
    assert_mesh_matches_measure_solid(
        &planes_from_asc_schedule(&bench),
        "real schedule: Bench design",
    );
}

/// The vertex-id-only fields (`facet_id`, `indices`) and geometry
/// (`positions`, `normals`) must be byte-identical (not just
/// numerically close) across two calls with the same input -- the same
/// determinism contract `measurement_is_deterministic` checks for
/// `measure_solid`.
#[test]
fn build_solid_mesh_is_deterministic() {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let planes = vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
        (DVec3::NEG_Y, 0.5),
        (DVec3::new(s, s, 0.0), s),
        (DVec3::new(-s, s, 0.0), s),
        (DVec3::new(0.0, s, s), s),
        (DVec3::new(0.0, s, -s), s),
    ];
    let (SolidStatus::Closed(a), SolidStatus::Closed(b)) =
        (build_solid_mesh(&planes), build_solid_mesh(&planes))
    else {
        panic!("fixture must close");
    };
    assert_eq!(a.facet_id, b.facet_id);
    assert_eq!(a.indices, b.indices);
    assert_eq!(a.positions.len(), b.positions.len());
    for (pa, pb) in a.positions.iter().zip(&b.positions) {
        assert_eq!(
            (pa.x.to_bits(), pa.y.to_bits(), pa.z.to_bits()),
            (pb.x.to_bits(), pb.y.to_bits(), pb.z.to_bits())
        );
    }
    for (na, nb) in a.normals.iter().zip(&b.normals) {
        assert_eq!(
            (na.x.to_bits(), na.y.to_bits(), na.z.to_bits()),
            (nb.x.to_bits(), nb.y.to_bits(), nb.z.to_bits())
        );
    }
}

/// A schedule missing its closing planes (no floor) must report
/// `Unbounded` naming at least one real (non-blank) plane index, not
/// silently blank or panic -- the editor-facing case this status exists
/// for.
#[test]
fn build_solid_mesh_reports_unbounded_with_escaping_planes() {
    let planes = vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ];
    match build_solid_mesh(&planes) {
        SolidStatus::Unbounded { escaping } => {
            assert!(!escaping.is_empty(), "expected at least one escaping plane");
            assert!(escaping.iter().all(|&i| i < planes.len()));
            let mut sorted = escaping.clone();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(
                escaping, sorted,
                "escaping indices must be sorted and deduped"
            );
        }
        other => panic!("expected Unbounded, got {other:?}"),
    }
}

/// Six planes all through the origin collapse the "solid" to a single
/// point: bounded (nothing escapes the blank), but with 1 distinct
/// vertex, far short of the 4 a real polytope needs.
#[test]
fn build_solid_mesh_reports_degenerate_for_too_few_vertices() {
    let planes = vec![
        (DVec3::X, 0.0),
        (DVec3::NEG_X, 0.0),
        (DVec3::Y, 0.0),
        (DVec3::NEG_Y, 0.0),
        (DVec3::Z, 0.0),
        (DVec3::NEG_Z, 0.0),
    ];
    match build_solid_mesh(&planes) {
        SolidStatus::Degenerate {
            vertex_count,
            volume,
        } => {
            assert!(vertex_count < 4, "vertex_count {vertex_count}");
            assert!(volume.is_none() || volume == Some(0.0));
        }
        other => panic!("expected Degenerate, got {other:?}"),
    }
}

/// A box flattened to zero height (`y` pinned to exactly 0 by both the
/// `+Y` and `-Y` planes) has 4 distinct vertices -- enough to pass the
/// vertex-count gate -- but zero volume: bounded, not too few vertices,
/// yet still not a real solid.
#[test]
fn build_solid_mesh_reports_degenerate_for_zero_volume() {
    let planes = vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.0),
        (DVec3::NEG_Y, 0.0),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ];
    match build_solid_mesh(&planes) {
        SolidStatus::Degenerate {
            vertex_count,
            volume,
        } => {
            assert_eq!(vertex_count, 4);
            // The four side faces of the flat box have two corners each and
            // no ring, so the boundary is not a closed shell and carries no accepted volume
            // (`volume_from_rings`): `None`, as `SolidStatus::Degenerate` documents for a sum
            // that is not a real volume.
            assert_eq!(volume, None);
        }
        other => panic!("expected Degenerate, got {other:?}"),
    }
}

/// A duplicated plane (the same normal and offset listed twice, e.g. a
/// tier appearing in two rows) must not produce duplicate overlapping
/// geometry -- `build_solid_mesh` must dedup exactly like `measure_solid`
/// does, and the escaping/facet indices it reports must still refer to
/// the ORIGINAL (pre-dedup) plane list position, not the deduped one.
#[test]
fn build_solid_mesh_dedups_planes_and_maps_indices_to_the_original_list() {
    let planes = vec![
        (DVec3::X, 1.0),
        (DVec3::X, 1.0), // duplicate of index 0
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ];
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("fixture must close");
    };
    assert_watertight(&mesh, "duplicate-plane box");
    // Exactly one of the two bit-identical `+X` planes (index 0 or 1)
    // should own a face -- never both, and never any index >= len.
    let x_owners: Vec<usize> = mesh
        .rings
        .iter()
        .map(|&(idx, _)| idx)
        .filter(|&idx| idx == 0 || idx == 1)
        .collect();
    assert_eq!(
        x_owners.len(),
        1,
        "expected exactly one +X facet owner among indices [0, 1], got {x_owners:?}"
    );
    assert!(mesh.facet_id.iter().all(|&f| f < planes.len()));
    let want_volume = measure_solid(&planes).expect("must measure").volume;
    let got_volume = mesh_divergence_volume(&mesh);
    assert!((got_volume - want_volume).abs() < 1e-9);
}

/// The "Bench design" design: the five tiers of PC 45.149 Round Trichecker-12 (Fred W. Van Sant,
/// facetdiagrams.org), read from the design library, under its own header and with a table
/// tier added. `None` without the library (see `pleochroma_vault::test_designs`).
fn bench_design() -> Option<String> {
    use pleochroma_vault::test_designs::{self, TestDesign};
    let text = test_designs::asc(TestDesign::RoundTrichecker12)?;
    let tiers = test_designs::pick_lines(
        &text,
        &[
            "a -41.000000",
            "a -90.000000",
            "a 29.730000",
            "a 25.000000",
            "a 10.000000",
        ],
    )?;
    Some(format!(
        "GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Bench design\n{tiers}a 0.000000 0.44000000 n T\n"
    ))
}

/// A mesh with more vertices than a `u32` index holds is refused, not a panic: the fan
/// extent of a count past the limit is `None`, and the status for it is not `Closed`. Tested
/// on the counts, not on a mesh that size.
#[test]
fn a_mesh_past_the_u32_index_range_is_refused_not_a_panic() {
    use crate::geometry::stone_metrics::mesh::fan_extent;
    let max = usize::try_from(u32::MAX).expect("a 64-bit target");
    assert_eq!(fan_extent(0, 3), Some((0, 3)));
    assert_eq!(fan_extent(10, 4), Some((10, 4)));
    // The last fan index is `base + k`: it must fit as well.
    assert_eq!(fan_extent(max - 4, 4), Some((u32::MAX - 4, 4)));
    assert_eq!(fan_extent(max - 3, 4), None, "base + k would pass u32::MAX");
    // Past `u32` only exists where `usize` is wider.
    if let Some(over) = max.checked_add(1) {
        assert_eq!(fan_extent(over, 3), None, "the vertex count is past u32");
        assert_eq!(fan_extent(0, over), None, "the ring is past u32");
    }
}
