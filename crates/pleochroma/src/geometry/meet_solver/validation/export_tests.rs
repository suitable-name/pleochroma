//! The two schedule exporters and the vertex membership of [`vertex_meet_groups`].

use super::*;
use crate::geometry::{cuts::gear::MAX_GEAR_TEETH, plane::GpuFacetPlane};
use glam::{DVec3, Vec3};
use pleochroma_formats::asc::{parse_asc, to_asc_string};

type Export = fn(&AscSchedule, &[SolvedTier]) -> Result<AscSchedule, ReconstructionError>;

const EXPORTERS: [Export; 2] = [build_reconstructed_schedule, build_estimated_schedule];

const INVALID: ObservationStatus = ObservationStatus::Failed(ObservationReason::InvalidInput);
const NON_FINITE: ObservationStatus = ObservationStatus::Failed(ObservationReason::NonFinite);

fn three_tiers() -> AscSchedule {
    parse_asc("g 4 0.0\ny 1 n\nI 1.72\na 90.0 1.0 0 1 2 3\na 45.0 0.5 0.5\na 0.0 0.7 n T\n")
        .expect("three-tier schedule")
}

fn measured() -> Vec<SolvedTier> {
    vec![
        SolvedTier::given(1.0),
        SolvedTier::given(0.0),
        SolvedTier::given(0.6),
    ]
}

const fn estimate(mast: f64) -> SolvedTier {
    SolvedTier {
        mast,
        strategy: SolveStrategy::LeastSquaresFallback,
        detail: String::new(),
    }
}

const fn failed_row() -> SolvedTier {
    SolvedTier {
        mast: 0.25,
        strategy: SolveStrategy::Failed,
        detail: String::new(),
    }
}

/// Both exporters refuse `schedule` with exactly `tier` and `status` and leave it as it was.
fn assert_refused(
    schedule: &AscSchedule,
    solved: &[SolvedTier],
    tier: Option<usize>,
    status: ObservationStatus,
) {
    let before = format!("{schedule:?}");
    for export in EXPORTERS {
        assert_eq!(
            export(schedule, solved),
            Err(ReconstructionError { tier, status })
        );
    }
    assert_eq!(format!("{schedule:?}"), before);
}

/// An invalid header or a wrong row count is a schedule-level refusal of both exporters.
/// Fails when the gear or the row count is not checked before the rows.
#[test]
fn both_exports_refuse_a_bad_gear_or_row_count_at_schedule_level() {
    let beyond = i32::try_from(MAX_GEAR_TEETH + 1).expect("the gear limit fits i32");
    for teeth in [0, beyond] {
        let mut schedule = three_tiers();
        schedule.gear_teeth = teeth;
        assert_refused(&schedule, &measured(), None, INVALID);
    }
    assert_refused(&three_tiers(), &measured()[..2], None, INVALID);
    let error = build_reconstructed_schedule(&three_tiers(), &[]).expect_err("no rows");
    assert_eq!(
        error.to_string(),
        "the cutting instructions cannot be reconstructed (Failed(InvalidInput))"
    );
}

/// A bad angle or index names the first bad tier, also when later tiers are bad too.
/// Fails when the last fault is returned, or when estimated exports skip the validation.
#[test]
fn both_exports_name_the_first_tier_with_a_bad_angle_or_index() {
    for angle in [f64::NAN, f64::INFINITY] {
        let mut schedule = three_tiers();
        schedule.tiers[1].angle_deg = angle;
        schedule.tiers[2].angle_deg = angle;
        assert_refused(&schedule, &measured(), Some(1), NON_FINITE);
    }
    for index in [f64::NAN, f64::INFINITY] {
        let mut schedule = three_tiers();
        schedule.tiers[1].indices[0] = index;
        schedule.tiers[2].indices = vec![index];
        assert_refused(&schedule, &measured(), Some(1), NON_FINITE);
    }
    // 2^52 is finite but has no sub-tooth resolution left.
    let mut schedule = three_tiers();
    schedule.tiers[1].indices[0] = 4_503_599_627_370_496.0;
    schedule.tiers[2].angle_deg = f64::NAN;
    assert_refused(&schedule, &measured(), Some(1), INVALID);
}

/// The plane total counts the six blank planes and one instance for a row without
/// indices. Fails when only explicit indices are counted or when the cap itself is refused.
#[test]
fn both_exports_accept_the_plane_cap_and_refuse_one_plane_more() {
    let mut schedule = three_tiers();
    // 6 blank + 392 + 1 (no index) + 1 (no index) = 400.
    schedule.tiers[0].indices = vec![0.0; MAX_PLANES - 8];
    schedule.tiers[1].indices.clear();
    assert_eq!(schedule.tiers[2].indices.len(), 0);
    for export in EXPORTERS {
        let out = export(&schedule, &measured()).expect("exactly the cap exports");
        assert_eq!(out.tiers[1].mast.to_bits(), 0.0_f64.to_bits());
    }
    schedule.tiers[0].indices.push(0.0);
    assert_refused(&schedule, &measured(), Some(2), INVALID);
}

/// The strict exporter stops at an early estimate, the estimating one at the later
/// failed row. Fails when either exporter reports another row, status or displayed number.
#[test]
fn each_exporter_stops_at_its_own_first_unusable_row() {
    let schedule = three_tiers();
    let before = schedule.clone();
    let solved = [SolvedTier::given(1.0), estimate(0.5), failed_row()];
    let strict = build_reconstructed_schedule(&schedule, &solved).expect_err("estimate");
    assert_eq!(
        strict,
        ReconstructionError {
            tier: Some(1),
            status: ObservationStatus::Estimated(ObservationReason::FitFallback),
        }
    );
    assert_eq!(
        strict.to_string(),
        "tier 2 cannot be reconstructed (Estimated(FitFallback))"
    );
    let estimated = build_estimated_schedule(&schedule, &solved).expect_err("failed row");
    assert_eq!(
        estimated,
        ReconstructionError {
            tier: Some(2),
            status: ObservationStatus::Failed(ObservationReason::SolverFailed),
        }
    );
    assert_eq!(
        estimated.to_string(),
        "tier 3 cannot be reconstructed (Failed(SolverFailed))"
    );
    assert_eq!(schedule, before);

    for mast in [f64::NAN, f64::INFINITY] {
        let solved = [
            SolvedTier::given(1.0),
            SolvedTier::given(mast),
            failed_row(),
        ];
        assert_refused(&schedule, &solved, Some(1), NON_FINITE);
    }
}

const NEAR_MATCHES: [&str; 5] = [
    "Title",
    "MEET SOLVER tier 2 was recut by hand, not estimated (fit fallback)",
    "MEET SOLVER MeetPointSolver reconstruction, checked by hand",
    "RECONSTRUCTED by hand from MeetPointSolver reconstruction, then recut",
    "MEET SOLVER tier two estimated (fit fallback)",
];

fn annotated() -> AscSchedule {
    let mut text = String::from("GemCad 5.0\ng 96 3.0\ny 8 y\nI 1.76\n");
    for header in NEAR_MATCHES {
        text.push_str("H ");
        text.push_str(header);
        text.push('\n');
    }
    text.push_str("a 90.0 1.0 12 n G1 24 G Level the girdle\na -41.0 0.5 12 n P1 24\n");
    text.push_str("a 0.0 0.7 n T\nF Footnote\n");
    parse_asc(&text).expect("annotated schedule")
}

fn marker(status: &str, valid: usize) -> String {
    format!(
        "RECONSTRUCTED -- mast distances are solved, not original -- MeetPointSolver \
         reconstruction, {status} coverage {valid}/3 tiers. Verify before cutting."
    )
}

/// Exports, serializes and reparses, and compares the whole schedule with `original` in
/// which only `headers` and `masts` differ.
fn export_and_compare(
    export: Export,
    source: &AscSchedule,
    original: &AscSchedule,
    solved: &[SolvedTier],
    headers: &[String],
) -> AscSchedule {
    let out = export(source, solved).expect("usable rows");
    let parsed = parse_asc(&to_asc_string(&out).expect("serializes")).expect("reparses");
    let mut expected = original.clone();
    expected.headers = headers.to_vec();
    for (tier, sol) in expected.tiers.iter_mut().zip(solved) {
        tier.mast = sol.mast;
    }
    assert_eq!(parsed, expected);
    for (tier, sol) in parsed.tiers.iter().zip(solved) {
        assert_eq!(tier.mast.to_bits(), sol.mast.to_bits());
    }
    parsed
}

/// Repeated exports keep one coverage marker, only the current estimate notes and
/// every user header. Fails with a prefix match, which would delete the near-match notes.
#[test]
fn repeated_exports_keep_user_headers_and_one_current_coverage_marker() {
    let original = annotated();
    let user: Vec<String> = NEAR_MATCHES.iter().map(|&line| line.to_owned()).collect();
    assert_eq!(original.headers, user);
    let headers = |status: &str, valid: usize, estimated: &[usize]| {
        let mut all = vec![marker(status, valid)];
        all.extend(user.iter().cloned());
        all.extend(
            estimated
                .iter()
                .map(|tier| format!("MEET SOLVER tier {tier} estimated (fit fallback)")),
        );
        all
    };
    let third = 1.0 / 3.0;
    let mixed = [estimate(0.1 + 0.2), SolvedTier::given(third), estimate(0.0)];
    let first = export_and_compare(
        build_estimated_schedule,
        &original,
        &original,
        &mixed,
        &headers("estimated", 1, &[1, 3]),
    );
    let again = export_and_compare(
        build_estimated_schedule,
        &first,
        &original,
        &mixed,
        &headers("estimated", 1, &[1, 3]),
    );
    assert_eq!(again, first);

    let promoted = [mixed[1].clone(), mixed[1].clone(), estimate(0.0)];
    let second = export_and_compare(
        build_estimated_schedule,
        &again,
        &original,
        &promoted,
        &headers("estimated", 2, &[3]),
    );
    let all = [mixed[1].clone(), mixed[1].clone(), SolvedTier::given(0.7)];
    let done = export_and_compare(
        build_reconstructed_schedule,
        &second,
        &original,
        &all,
        &headers("measured", 3, &[]),
    );
    export_and_compare(
        build_reconstructed_schedule,
        &done,
        &original,
        &all,
        &headers("measured", 3, &[]),
    );
}

/// An unrelated reconstruction marker stays first and the coverage note follows it
/// once. Fails when the foreign marker is removed or the note is duplicated.
#[test]
fn an_unrelated_marker_keeps_the_first_place_over_repeated_exports() {
    const FOREIGN: &str =
        "RECONSTRUCTED -- mast distances are solved, not original -- angle-table reconstruction";
    let text = format!("g 4 0.0\ny 1 n\nI 1.72\nH {FOREIGN}\nH Notes\na 0.0 0.5 n T\n");
    let mut schedule = parse_asc(&text).expect("foreign marker");
    let expected = [
        FOREIGN,
        "MEET SOLVER MeetPointSolver reconstruction, measured coverage 1/1 tiers. \
         Verify before cutting.",
        "Notes",
    ];
    for _ in 0..3 {
        schedule =
            build_reconstructed_schedule(&schedule, &[SolvedTier::given(0.5)]).expect("measured");
        assert_eq!(schedule.headers, expected);
    }
}

/// A schedule without rows gets one "unavailable" marker, also when exported again.
/// Fails when the empty schedule is labelled measured or the marker accumulates.
#[test]
fn an_empty_schedule_is_marked_unavailable_once() {
    let mut schedule = three_tiers();
    schedule.tiers.clear();
    let expected = "RECONSTRUCTED -- mast distances are solved, not original -- \
                    MeetPointSolver reconstruction, unavailable coverage 0/0 tiers. \
                    Verify before cutting.";
    for export in EXPORTERS {
        let first = export(&schedule, &[]).expect("no rows is valid");
        assert_eq!(first.headers, [expected]);
        let second = export(&first, &[]).expect("exports again");
        assert_eq!(second.headers, [expected]);
    }
}

/// A facet `n . x <= distance`; `normal` need not be unit, `distance` is along the unit one.
#[derive(Clone, Copy)]
struct Face {
    normal: [f32; 3],
    distance: f32,
}

const fn face(normal: [f32; 3], distance: f32) -> Face {
    Face { normal, distance }
}

/// Builds the hull of `faces` and compares every vertex's group with the faces whose
/// equations its analytic corner satisfies.
fn assert_membership(faces: &[Face], corners: &[[f64; 3]]) {
    let planes = faces
        .iter()
        .map(|f| {
            GpuFacetPlane::try_new(Vec3::from_array(f.normal), -f.distance).expect("valid face")
        })
        .collect();
    let hull = GemPolyhedron::from_planes(planes).expect("closed solid");
    let groups = vertex_meet_groups(&hull);
    assert_eq!(hull.vertices.len(), corners.len());
    assert_eq!(groups.len(), corners.len());
    let mut matched = Vec::new();
    for &corner in corners {
        let corner = DVec3::from_array(corner);
        let vertex = hull
            .vertices
            .iter()
            .position(|v| v.as_dvec3().distance(corner) < 1e-5)
            .unwrap_or_else(|| panic!("no hull vertex at {corner}"));
        let expected: Vec<usize> = faces
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                let normal = Vec3::from_array(f.normal).as_dvec3().normalize();
                (normal.dot(corner) - f64::from(f.distance)).abs() < 1e-6
            })
            .map(|(i, _)| i)
            .collect();
        assert_eq!(groups[vertex], expected, "corner {corner}");
        matched.push(vertex);
    }
    matched.sort_unstable();
    matched.dedup();
    assert_eq!(
        matched.len(),
        corners.len(),
        "every vertex has its own corner"
    );
}

/// Each corner of a 1 x 2 x 3 box names exactly its three faces, in any face order.
/// Fails when two face ids are swapped or one is dropped.
#[test]
fn every_box_vertex_names_exactly_its_three_faces() {
    let mut faces = vec![
        face([1.0, 0.0, 0.0], 1.0),
        face([-1.0, 0.0, 0.0], 1.0),
        face([0.0, 1.0, 0.0], 2.0),
        face([0.0, -1.0, 0.0], 2.0),
        face([0.0, 0.0, 1.0], 3.0),
        face([0.0, 0.0, -1.0], 3.0),
    ];
    let mut corners = Vec::new();
    for x in [-1.0, 1.0] {
        for y in [-2.0, 2.0] {
            for z in [-3.0, 3.0] {
                corners.push([x, y, z]);
            }
        }
    }
    assert_membership(&faces, &corners);
    faces.rotate_left(1);
    faces.reverse();
    assert_membership(&faces, &corners);
}

/// The apex of a square pyramid names all four side faces, each base corner three.
/// Fails when one face is dropped at the apex, although three would still remain.
#[test]
fn the_pyramid_apex_names_all_four_side_faces() {
    let side = std::f32::consts::FRAC_1_SQRT_2;
    let mut faces = vec![
        face([1.0, 1.0, 0.0], side),
        face([-1.0, 1.0, 0.0], side),
        face([0.0, 1.0, 1.0], side),
        face([0.0, 1.0, -1.0], side),
        face([0.0, -1.0, 0.0], 0.5),
    ];
    let corners = [
        [0.0, 1.0, 0.0],
        [1.5, -0.5, 1.5],
        [1.5, -0.5, -1.5],
        [-1.5, -0.5, 1.5],
        [-1.5, -0.5, -1.5],
    ];
    assert_membership(&faces, &corners);
    faces.swap(0, 4);
    faces.swap(1, 2);
    assert_membership(&faces, &corners);
}

/// A hull without vertices has no groups.
#[test]
fn an_empty_hull_has_no_meet_groups() {
    let hull = GemPolyhedron {
        vertices: Vec::new(),
        facet_planes: Vec::new(),
        facet_polygons: Vec::new(),
        triangle_indices: Vec::new(),
        bounding_radius: 0.0,
    };
    assert_eq!(vertex_meet_groups(&hull), [] as [Vec<usize>; 0]);
}
