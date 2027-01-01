//! Tests of the import report: the verdict, the findings with their places, the repaired
//! triangles, the outline and the read progress, on small fixtures.

use super::{
    FindingKind, ImportNotes, ImportReport, LEVEL_INFO, LEVEL_PROBLEM, LEVEL_REPAIRED,
    ReadProgress, ScanImport, ScanVerdict, crossing_place,
    fixtures::{CUBE_OBJ, bar_with_cavity_and_hole, cube_at, obj_of},
    import_scan, parse_mesh_progress, parse_obj_mesh,
};
use glam::DVec3;

/// Two 10 mm cubes, the second shifted by 5 mm along every axis: their surfaces cross.
fn crossing_cubes() -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let (mut points, mut triangles) = cube_at(DVec3::ZERO, 10.0);
    let (more, more_tris) = cube_at(DVec3::splat(5.0), 10.0);
    let offset = u32::try_from(points.len()).expect("a small mesh");
    points.extend(more);
    triangles.extend(more_tris.iter().map(|t| t.map(|v| v + offset)));
    (points, triangles)
}

/// The import of `points` and `triangles` with no parser note and no size check.
fn imported(points: &[DVec3], triangles: &[[u32; 3]]) -> ScanImport {
    import_scan(points, triangles, None, |_| None).expect("the fixture imports")
}

#[test]
fn a_closed_cube_is_the_scan_itself_and_says_nothing() {
    let (points, triangles) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    let scan = imported(&points, &triangles);
    assert_eq!(scan.report.verdict, ScanVerdict::ScanItself);
    assert_eq!(scan.report.verdict.index(), 0);
    assert!(
        scan.report.findings.is_empty(),
        "{:?}",
        scan.report.findings
    );
    assert_eq!(scan.note, None);
    assert_eq!(scan.report.triangles, 12);
    assert_eq!(scan.report.cavities, 0);
    assert_eq!(scan.report.outline_planes, 6);
    assert!(scan.report.repaired_triangles.is_empty() && scan.report.crossings.is_empty());
    assert_eq!(scan.layers.outline.len(), 12, "the twelve edges of a cube");
}

#[test]
fn a_mesh_with_a_big_hole_falls_back_to_its_outline_and_says_why() {
    let (points, mut triangles) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    triangles.pop();
    let scan = imported(&points, &triangles);
    assert_eq!(scan.report.verdict, ScanVerdict::ConvexOutline);
    let note = scan.note.expect("the old note is kept");
    assert!(
        note.contains("its convex outline is used instead"),
        "{note}"
    );
    let [finding] = scan.report.findings.as_slice() else {
        panic!("one finding: {:?}", scan.report.findings);
    };
    assert_eq!(finding.level, LEVEL_PROBLEM);
    assert_eq!(finding.kind, FindingKind::Fallback);
    assert!(
        finding.text.starts_with("The mesh surface has a hole"),
        "{}",
        finding.text
    );
    assert_eq!(finding.place, None);
}

#[test]
fn an_obj_written_from_a_mesh_reads_back_as_the_same_mesh() {
    let (points, triangles) = bar_with_cavity_and_hole();
    let (read_points, read_triangles) =
        parse_obj_mesh(&obj_of(&points, &triangles)).expect("the written file parses");
    assert_eq!(read_points, points);
    assert_eq!(read_triangles, triangles);
    assert_eq!(obj_of(&[DVec3::new(0.0, 1.5, 2.0)], &[]), "v 0 1.5 2\n");
}

#[test]
fn a_small_hole_is_repaired_and_its_triangles_are_marked_with_a_place() {
    let (points, triangles) = bar_with_cavity_and_hole();
    let scan = imported(&points, &triangles);
    assert_eq!(scan.report.verdict, ScanVerdict::ScanItself);
    let note = scan.note.as_deref().expect("the old note is kept");
    assert!(note.starts_with("The mesh was repaired:"), "{note}");
    let filled = scan
        .report
        .finding_of(FindingKind::Filled)
        .expect("a finding for the hole");
    assert_eq!(filled.level, LEVEL_REPAIRED);
    assert!(filled.text.starts_with("Filled 1 hole"), "{}", filled.text);
    let place = filled.place.expect("the fill has a place");
    assert!(
        place[0] <= 100.0 && place[1] <= 4.0 && place[2] <= 4.0,
        "{place:?}"
    );
    assert_eq!(scan.report.repaired_triangles.len(), 1);
    assert_eq!(scan.layers.repaired.len(), 1);
    assert_eq!(scan.report.cavities, 1);
    assert_eq!(scan.report.triangles, triangles.len());
}

#[test]
fn a_mesh_that_crosses_itself_uses_its_outline_and_names_the_place() {
    let (points, triangles) = crossing_cubes();
    let scan = imported(&points, &triangles);
    assert_eq!(scan.report.verdict, ScanVerdict::ConvexOutline);
    let crossing = scan
        .report
        .finding_of(FindingKind::Crossing)
        .expect("a finding for the crossing");
    assert_eq!(crossing.level, LEVEL_PROBLEM);
    assert!(
        crossing.text.starts_with("The mesh crosses itself in"),
        "{}",
        crossing.text
    );
    assert!(crossing.detail.contains("near x"), "{}", crossing.detail);
    let place = crossing.place.expect("the crossing has a place");
    for coordinate in place {
        assert!((0.0..=15.0).contains(&coordinate), "{place:?}");
    }
    assert_eq!(scan.report.crossings, vec![place]);
    assert_eq!(scan.layers.crossings.len(), 1);
    assert!(!scan.layers.outline.is_empty(), "the outline used is drawn");
}

#[test]
fn a_point_cloud_is_planned_on_its_outline_with_an_info_finding() {
    let (points, _) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    let scan = imported(&points, &[]);
    assert_eq!(scan.report.verdict, ScanVerdict::ConvexOutline);
    let [finding] = scan.report.findings.as_slice() else {
        panic!("one finding: {:?}", scan.report.findings);
    };
    assert_eq!(
        (finding.level, finding.kind),
        (LEVEL_INFO, FindingKind::NoFaces)
    );
    assert!(finding.text.contains("no faces"), "{}", finding.text);
    assert!(scan.note.expect("a note").contains("no faces"));
    assert_eq!(scan.report.triangles, 0);
}

#[test]
fn the_refusal_of_the_size_check_is_the_error_of_the_import() {
    let (points, triangles) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    let error = import_scan(&points, &triangles, None, |_| Some("too small".to_string()))
        .expect_err("refused");
    assert_eq!(error, "too small");
    let report = ImportReport::refused(&error);
    assert_eq!(report.verdict, ScanVerdict::Refused);
    assert_eq!(report.verdict.index(), 2);
    assert_eq!(report.verdict_text, "too small");
}

#[test]
fn the_notes_of_a_repair_become_one_finding_per_clause() {
    let notes = ImportNotes {
        repair_note: Some(
            "The mesh was repaired: closed gaps by joining 12 vertices closer than 0.010 mm; \
             turned 3 faces to wind the surface consistently; filled 2 holes, the largest 0.4 mm across.",
        ),
        ..ImportNotes::default()
    };
    let report = ImportReport::from_notes(&notes);
    let kinds: Vec<FindingKind> = report.findings.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            FindingKind::Joined,
            FindingKind::Turned,
            FindingKind::Filled
        ]
    );
    assert!(report.findings.iter().all(|f| f.level == LEVEL_REPAIRED));
    assert_eq!(
        report.findings[0].text,
        "Closed gaps by joining 12 vertices closer than 0.010 mm"
    );
    assert_eq!(report.verdict, ScanVerdict::ScanItself);
}

#[test]
fn a_smooth_scan_keeps_the_scan_and_tells_the_grid_outline() {
    let note = "The scan's outline had 900 faces; a simplified outline of 48 planes is used for the \
                grid, and the scan itself decides where the material is.";
    let report = ImportReport::from_notes(&ImportNotes {
        outline_note: Some(note),
        ..ImportNotes::default()
    });
    assert_eq!(report.verdict, ScanVerdict::ScanItself);
    let [finding] = report.findings.as_slice() else {
        panic!("one finding");
    };
    assert_eq!(
        (finding.level, finding.kind),
        (LEVEL_INFO, FindingKind::Outline)
    );
    assert_eq!(finding.text, note, "the note's own words");
}

#[test]
fn the_crossing_place_is_read_from_the_note_in_the_files_coordinates() {
    let note =
        "the mesh crosses itself in at least 16 places, the first near x 12.30, y -4.05, z 7.80 mm";
    assert_eq!(crossing_place(note), Some([12.3, -4.05, 7.8]));
    assert_eq!(crossing_place("the mesh has a hole"), None);
    assert_eq!(crossing_place("the first near x 1.00, y 2.00 mm"), None);
}

#[test]
fn a_saved_plan_reports_that_it_was_repaired_on_import() {
    let report = ImportReport::saved(true, 6, 1200, 1);
    assert_eq!(report.verdict, ScanVerdict::ScanItself);
    assert_eq!(report.findings[0].kind, FindingKind::Saved);
    assert_eq!(
        report.findings[0].text,
        "Saved with the plan, repaired on import"
    );
    assert_eq!(
        ImportReport::saved(false, 6, 0, 0).verdict,
        ScanVerdict::ConvexOutline
    );
}

#[test]
fn an_obj_read_counts_its_triangles_and_reaches_one() {
    let progress = ReadProgress::default();
    assert_eq!(progress.fraction(), None, "nothing known before the read");
    let (points, triangles, note) =
        parse_mesh_progress(CUBE_OBJ.as_bytes(), Some("obj"), &progress).expect("parses");
    assert_eq!((points.len(), triangles.len(), note), (8, 12, None));
    assert_eq!(progress.fraction(), Some(1.0));
    // A binary format does not count: the progress stays unknown.
    let other = ReadProgress::default();
    let stl = super::fixtures::binary_stl_of("solid", &points, &triangles);
    parse_mesh_progress(&stl, Some("stl"), &other).expect("parses");
    assert_eq!(other.fraction(), None);
}

#[test]
fn layers_scale_only_for_the_same_shape() {
    let (points, triangles) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    let scan = imported(&points, &triangles);
    let layers = scan.layers;
    assert_eq!(layers.scale_for(&scan.base), Some(1.0));
    let doubled = scan.base.try_scaled(2.0).expect("scales");
    let doubled = layers.scale_for(&doubled).expect("the same scan, bigger");
    assert!((doubled - 2.0).abs() < 1e-12);
}

/// A scan of proportional bounds is another scan: the layers of one are not
/// kept for the other, and a scaled copy of the scan keeps its layers scaled.
#[test]
fn proportional_scans_do_not_share_layers() {
    let (points, triangles) = parse_obj_mesh(CUBE_OBJ).expect("parses");
    let small = imported(&points, &triangles);
    let bigger: Vec<DVec3> = points.iter().map(|&p| p * 2.0).collect();
    let large = imported(&bigger, &triangles);
    assert_eq!(
        small.layers.scale_for(&large.base),
        None,
        "the same proportions, another scan"
    );
    assert_eq!(large.layers.scale_for(&small.base), None);
    let fitted = small.base.try_scaled(2.0).expect("scales");
    assert_eq!(small.layers.scale_for(&fitted), Some(2.0));
    assert_eq!(large.layers.scale_for(&fitted), None);
}
