//! [`build_solid_mesh`] coverage: agreement with `measure_solid`'s volume,
//! determinism, and the `Unbounded`/`Degenerate` status variants.

use glam::DVec3;

use super::{
    assert_mesh_matches_measure_solid, assert_watertight, mesh_divergence_volume,
    planes_from_asc_schedule,
};
use crate::geometry::stone_metrics::{SolidStatus, build_solid_mesh, measure_solid};

#[test]
fn build_solid_mesh_matches_measure_solid_on_a_plain_box() {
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

#[test]
fn build_solid_mesh_matches_measure_solid_on_a_hip_roofed_block() {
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

#[test]
fn build_solid_mesh_matches_measure_solid_on_a_real_schedule() {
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
            assert_eq!(volume, Some(0.0));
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
