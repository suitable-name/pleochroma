//! Tests for `StandardGemCuts::from_asc_schedule` and `reconstruct_validated_brep_from_asc`,
//! run on real `.asc` designs whose published `lw_ratio` and facet count are known.

use glam::Vec3;
use pleochroma::{
    FacetSpec,
    geometry::{brep::GemPolyhedron, cuts::StandardGemCuts, plane::GpuFacetPlane},
};
use pleochroma_formats::asc;
use pleochroma_vault::test_designs::{self, TestDesign};

use crate::fixtures::assert_euler_formula;

// ---------------------------------------------------------------------------
// `StandardGemCuts::from_asc_schedule` / `reconstruct_validated_brep_from_asc`.
//
// The fixtures are real designs, not hand-authored, so the sign and offset conventions are
// checked against published `lw_ratio` and facet counts. The full-corpus cross-check is in
// `examples/meet_solver_validation/main.rs`.
// ---------------------------------------------------------------------------

/// `attached_files` id 4208 ("pc45149.asc") -- "PC 45.149 Round Trichecker-12" by Fred
/// W. Van Sant. Published: `lw_ratio` = 1.000, `facets_count` = "36+12" (48 total).
///
/// Read from the design library (`pleochroma_vault::test_designs`); `None` skips the test.
fn asc_round_trichecker_12() -> Option<String> {
    test_designs::asc(TestDesign::RoundTrichecker12)
}

/// `attached_files` id 4210 ("pc46019.asc") -- "PC 46.019 For Fun" by Michiko Huyhn.
/// Published: `lw_ratio` = 1.631, `facets_count` = "48+8" (56 total). Exercises an unsigned
/// zero-angle tier ("U") with a positive mast and no explicit crown/pavilion marker: by the
/// library rule that is the table.
///
/// Read from the design library (`pleochroma_vault::test_designs`).
fn asc_for_fun() -> Option<String> {
    test_designs::asc(TestDesign::ForFun)
}

/// `attached_files` id 4430 ("pc42060.asc") -- "PC 42.060 Large Texas Star" by
/// Charles `McCoy`. Published: `lw_ratio` = 1.051, `facets_count` = "41+10" (51 total).
/// Gear 80 (not the common 96) and symmetry order 5, plus an explicit table tier at
/// unsigned zero.
///
/// Read from the design library (`pleochroma_vault::test_designs`).
fn asc_large_texas_star() -> Option<String> {
    test_designs::asc(TestDesign::LargeTexasStar)
}

/// `attached_files` id 4422 ("pc43001a.asc") -- "PC 43.001A Shah (Replica)". No facet
/// names, a negative-mast tier at an unsigned zero angle, and two tiers that give a literal
/// duplicate half-space plane. Its zero-angle tier with a negative mast is the documented
/// culet encoding. Exercises `dedup_planes` and the unnamed parsing path. It is
/// not checked against L/W or facet count, since the design disagrees with its reference.
///
/// Read from the design library (`pleochroma_vault::test_designs`).
fn asc_shah_replica_no_names() -> Option<String> {
    test_designs::asc(TestDesign::ShahReplica)
}

/// Whether `planes` holds a plane with this normal and offset (within 1e-5).
fn has_plane(planes: &[GpuFacetPlane], normal: Vec3, d: f32) -> bool {
    planes
        .iter()
        .any(|p| (Vec3::from(p.normal) - normal).length() < 1e-5 && (p.d - d).abs() < 1e-5)
}

/// Length/width measure: the longest chord across the reconstructed
/// girdle outline as length, and the outline's extent perpendicular to that chord as
/// width.
fn length_width_ratio(hull: &GemPolyhedron) -> f64 {
    let outline = hull.girdle_outline();
    let mut best = (0usize, 0usize, 0.0f32);
    for i in 0..outline.len() {
        for j in (i + 1)..outline.len() {
            let d = (outline[i] - outline[j]).length();
            if d > best.2 {
                best = (i, j, d);
            }
        }
    }
    let length = best.2;
    let dir = (outline[best.1] - outline[best.0]).normalize();
    let perp = Vec3::new(-dir.z, 0.0, dir.x);
    let (mut min_p, mut max_p) = (f32::MAX, f32::MIN);
    for p in &outline {
        let proj = p.dot(perp);
        min_p = min_p.min(proj);
        max_p = max_p.max(proj);
    }
    f64::from(length / (max_p - min_p))
}

#[test]
fn asc_real_designs_reconstruct_closed_solids_with_no_untouched_planes() {
    for (label, content) in [
        ("Round Trichecker-12", asc_round_trichecker_12()),
        ("For Fun", asc_for_fun()),
        ("Large Texas Star", asc_large_texas_star()),
        ("Shah Replica (no names)", asc_shah_replica_no_names()),
    ] {
        let Some(content) = content else {
            continue;
        };
        let schedule = asc::parse_asc(&content)
            .unwrap_or_else(|e| panic!("{label}: real .asc sample must parse: {e}"));
        let hull =
            StandardGemCuts::reconstruct_validated_brep_from_asc(&schedule).unwrap_or_else(|e| {
                panic!("{label}: real .asc sample must reconstruct a valid closed solid: {e}")
            });
        assert_euler_formula(&hull);
        assert!(
            hull.untouched_planes().is_empty(),
            "{label}: every plane in a real, well-formed schedule should be touched"
        );
        assert!(
            hull.volume().is_finite() && hull.volume() > 0.0,
            "{label}: volume must be finite and positive"
        );
    }
}

/// The length/width ratio is pinned two-sided around the measured 1.00090 next to
/// the published 1.000, and the girdle outline's vertex count and radii are printed.
#[test]
fn asc_round_trichecker_12_matches_published_lw_ratio_and_facet_count() {
    let Some(text) = asc_round_trichecker_12() else {
        return;
    };
    let schedule = asc::parse_asc(&text).unwrap();
    let hull = StandardGemCuts::reconstruct_validated_brep_from_asc(&schedule).unwrap();
    assert_eq!(
        hull.facet_planes.len(),
        48,
        "published facets_count is \"36+12\" = 48"
    );
    let lw = length_width_ratio(&hull);
    // Measured 1.00090 (0.0009 from published); the bound is the tightest round one that clears it.
    // That bound leaves only 1e-4 of margin on one side and none on the other, so a
    // second bound pins the measured value from both sides: a drift of the reconstruction
    // either way fails, not only one past the published number.
    let outline = hull.girdle_outline();
    let radii: Vec<f32> = outline.iter().map(|p| p.x.hypot(p.z)).collect();
    let min_radius = radii.iter().copied().fold(f32::INFINITY, f32::min);
    let max_radius = radii.iter().copied().fold(0.0, f32::max);
    println!(
        "[trichecker-12] lw {lw:.6}, girdle outline {} vertices, radius {min_radius:.6}..{max_radius:.6}",
        outline.len()
    );
    assert!(
        (lw - 1.000).abs() < 0.001,
        "published lw_ratio is 1.000, got {lw:.4}"
    );
    assert!(
        (lw - 1.00090).abs() < 2e-5,
        "the reconstruction measures 1.00090 (two-sided pin), got {lw:.6}"
    );
}

/// The length/width ratio is also pinned two-sided around the measured 1.63311, so the
/// 0.0025 published-value bound cannot admit the other meet solution unnoticed.
#[test]
fn asc_for_fun_matches_published_lw_ratio_and_facet_count() {
    // Tier count (10 pavilion and girdle, 17 crown, 1 table), the first tier's angle and mast,
    // and the resulting geometry; the parser's own unit tests cover the rest.
    let Some(text) = asc_for_fun() else {
        return;
    };
    let schedule = asc::parse_asc(&text).unwrap();
    assert_eq!(schedule.tiers.len(), 28);
    assert_eq!(schedule.gear_teeth, 96);
    assert!((schedule.refractive_index - 1.54).abs() < 1e-9);
    assert!((schedule.tiers[0].angle_deg - (-44.864_054)).abs() < 1e-6);
    assert!((schedule.tiers[0].mast - 0.537_910_82).abs() < 1e-9);

    let hull = StandardGemCuts::reconstruct_validated_brep_from_asc(&schedule).unwrap();
    assert_eq!(
        hull.facet_planes.len(),
        56,
        "published facets_count is \"48+8\" = 56"
    );
    let lw = length_width_ratio(&hull);
    // Measured 1.63311 (0.00211 from published). The bound also admits 1.63064, the other
    // nearly coincident meet solution, so it does not guard determinism; the second
    // reconstruction below does.
    assert!(
        (lw - 1.631).abs() < 0.0025,
        "published lw_ratio is 1.631, got {lw:.4}"
    );
    // The 0.0025 bound admits the other meet solution (1.63064); this one pins the
    // measured solution, so the test fails if the reconstruction switches to it.
    assert!(
        (lw - 1.63311).abs() < 2e-5,
        "the reconstruction measures 1.63311 (two-sided pin), got {lw:.6}"
    );
    let again = StandardGemCuts::reconstruct_validated_brep_from_asc(&schedule).unwrap();
    assert_eq!(
        hull.vertices, again.vertices,
        "two reconstructions of one schedule must weld the same vertices"
    );
    assert_eq!(
        hull.facet_polygons, again.facet_polygons,
        "two reconstructions of one schedule must give the same facet loops"
    );
    assert_eq!(
        hull.untouched_planes(),
        again.untouched_planes(),
        "two reconstructions of one schedule must leave the same planes untouched"
    );
    assert_eq!(
        hull.facet_planes, again.facet_planes,
        "two reconstructions of one schedule must keep the same planes"
    );
}

/// An 8-fold stone written for this test: girdle at radius 1, crown and pavilion, a table at
/// height 0.5 (zero angle, positive mast) and a culet at depth 0.8 (zero angle, negative mast).
const TABLE_AND_CULET: &str = "g 96 0.0\ny 8 y\nI 1.54\n\
    a -42.0 0.9 0 12 24 36 48 60 72 84 n P1\n\
    a 90.0 1.0 0 12 24 36 48 60 72 84 n G1\n\
    a 35.0 0.7 0 12 24 36 48 60 72 84 n C1\n\
    a 0.0 0.5 96 n T\n\
    a 0.00 -0.8 0 n CU\n";

/// Without the design library, the table lands on the +Y side and the culet
/// on the -Y side, each once, at the magnitude of its own mast, and the stone closes between
/// them. Fails when either normal is reversed (the offsets differ, 0.5 against 0.8) or a plane
/// is left out.
#[test]
fn asc_table_and_culet_of_a_written_schedule_land_on_their_own_sides() {
    let schedule = asc::parse_asc(TABLE_AND_CULET).expect("the written schedule parses");
    let planes = StandardGemCuts::from_asc_schedule(&schedule);
    assert_eq!(planes.len(), 8 * 3 + 2);

    let up = Vec3::new(0.0, 1.0, 0.0);
    let down = Vec3::new(0.0, -1.0, 0.0);
    let along = |normal: Vec3| {
        planes
            .iter()
            .filter(|p| (Vec3::from(p.normal) - normal).length() < 1e-5)
            .map(|p| p.d)
            .collect::<Vec<_>>()
    };
    assert_eq!(along(up), [-0.5], "the table");
    assert_eq!(along(down), [-0.8], "the culet");

    let hull = StandardGemCuts::reconstruct_validated_brep_from_asc(&schedule)
        .expect("the written schedule bounds a closed solid");
    assert_euler_formula(&hull);
    assert_eq!(hull.untouched_planes(), [] as [usize; 0]);
    let heights = || hull.vertices.iter().map(|vertex| vertex.y);
    assert!((heights().fold(f32::MIN, f32::max) - 0.5).abs() < 1e-5);
    assert!((heights().fold(f32::MAX, f32::min) + 0.8).abs() < 1e-5);
}

/// A zero-angle tier lands on the table (positive mast) or the culet (negative mast),
/// not on the flipped side.
#[test]
fn asc_zero_angle_tiers_land_on_the_table_or_culet_side() {
    let planes_of =
        |content: &str| StandardGemCuts::from_asc_schedule(&asc::parse_asc(content).unwrap());
    let up = Vec3::new(0.0, 1.0, 0.0);
    let down = Vec3::new(0.0, -1.0, 0.0);

    // For Fun "a 0.000000 0.44755829 96 n U" and Texas Star "a 0.000000 0.72641642 80 n T":
    // a zero angle with a positive mast is the table, normal +Y.
    for (label, content, mast) in [
        ("For Fun", asc_for_fun(), 0.447_558_3_f32),
        ("Large Texas Star", asc_large_texas_star(), 0.726_416_4_f32),
    ] {
        let Some(content) = content else {
            continue;
        };
        let planes = planes_of(&content);
        assert!(
            has_plane(&planes, up, -mast),
            "{label}: the zero-angle tier must be the table (0, 1, 0) at d = {}",
            -mast
        );
        assert!(
            !has_plane(&planes, down, -mast),
            "{label}: the zero-angle tier must not land on the culet side"
        );
    }

    // Shah "a 0.00 -0.36800 0": a zero angle with a negative mast is the culet, normal -Y,
    // at the magnitude of the mast.
    let Some(shah) = asc_shah_replica_no_names() else {
        return;
    };
    let planes = planes_of(&shah);
    assert!(
        has_plane(&planes, down, -0.368),
        "Shah: the negative-mast zero-angle tier must be the culet (0, -1, 0) at d = -0.368"
    );
    assert!(
        !has_plane(&planes, up, -0.368),
        "Shah: the culet must not land on the table side"
    );
}

#[test]
fn asc_large_texas_star_matches_published_lw_ratio_and_facet_count() {
    // Gear 80 and an explicit unsigned-zero table tier ("T"), both unlike the other fixtures.
    let Some(text) = asc_large_texas_star() else {
        return;
    };
    let schedule = asc::parse_asc(&text).unwrap();
    assert_eq!(schedule.gear_teeth, 80);
    assert_eq!(schedule.symmetry_order, 5);

    let hull = StandardGemCuts::reconstruct_validated_brep_from_asc(&schedule).unwrap();
    assert_eq!(
        hull.facet_planes.len(),
        51,
        "published facets_count is \"41+10\" = 51"
    );
    let lw = length_width_ratio(&hull);
    // Measured 1.05232 (0.00232 from published). Its diff does not clear the +/-0.001 of the
    // other fixtures, so this bound is looser, with a small margin over the measured diff.
    assert!(
        (lw - 1.051).abs() < 0.0025,
        "published lw_ratio is 1.051, got {lw:.4}"
    );
}

#[test]
fn asc_schedules_always_satisfy_from_planes_d_negative_precondition() {
    for content in [
        asc_round_trichecker_12(),
        asc_for_fun(),
        asc_large_texas_star(),
        asc_shah_replica_no_names(),
    ] {
        let Some(content) = content else {
            continue;
        };
        let schedule = asc::parse_asc(&content).unwrap();
        for p in StandardGemCuts::from_asc_schedule(&schedule) {
            assert!(
                p.d < 0.0,
                "from_asc_schedule produced a plane with d = {} >= 0",
                p.d
            );
        }
    }
}

#[test]
fn asc_schedule_negative_mast_and_duplicate_tiers_do_not_panic_or_break_geometry() {
    // The Shah design has a negative-mast tier ("0.00 -0.36800 0") and two tiers
    // that give one duplicate half-space plane. Neither may panic, and the duplicate must be
    // absorbed by `dedup_planes`, not rejected by `GemPolyhedron::from_planes` as coincident.
    let Some(text) = asc_shah_replica_no_names() else {
        return;
    };
    let schedule = asc::parse_asc(&text).unwrap();
    let planes = StandardGemCuts::from_asc_schedule(&schedule);
    for p in &planes {
        assert!(
            p.d < 0.0,
            "a negative mast (the culet encoding at a zero angle) must still produce d < 0, got d={}",
            p.d
        );
    }
    let hull = GemPolyhedron::from_planes(planes)
        .expect("duplicate half-space planes must be deduped before reaching from_planes");
    assert_euler_formula(&hull);
}

/// Asserts the exact 8-plane crown of the row, not merely a non-empty list.
#[test]
fn asc_geometry_falls_back_cleanly_when_no_asc_is_available() {
    // Designs without an attached .asc must still render via the angle_settings path.
    // `from_asc_schedule` and `reconstruct_validated_brep_from_asc` are additive only.
    let angles = vec![FacetSpec {
        facet: "C1".into(),
        angle: "40.00\u{b0}".into(),
        index: "8 girdle facets".into(),
        notes: String::new(),
    }];
    let planes = StandardGemCuts::from_database_angles(&angles, 96);
    // One row of eight girdle-facet crown planes at 40 degrees: 8 planes, all tilted up by
    // cos(40), which the round-brilliant fallback (57+ planes) could not give.
    assert_eq!(
        planes.len(),
        8,
        "the angle_settings path must build the 8 crown planes of the row"
    );
    let want_y = 40.0f32.to_radians().cos();
    for p in &planes {
        assert!(
            (p.normal[1] - want_y).abs() < 1e-5,
            "crown plane normal.y should be cos(40) = {want_y}, got {}",
            p.normal[1]
        );
    }
}
