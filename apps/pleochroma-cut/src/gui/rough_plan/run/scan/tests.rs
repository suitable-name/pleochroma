use super::{BTreeMap, SolidExtentsSource, SolidHull, StoredSolidExtents, ids_needing_scan};
use pleochroma_vault::model::solid_extents::SolidExtents;

/// The desktop's catalogue planes and its scan of a library record measure a cube of side 2
/// by the shared rule. Fails when either stops using the rule and the preform is measured
/// with the facets.
#[test]
fn a_scanned_record_is_measured_by_the_shared_rule() {
    use super::{Measurement, measure_record};
    use crate::gui::{
        batch::test_records::record_with,
        editor::{GeometryFidelity, resolve_catalogue_planes},
    };

    const ASC: &str = "GemCad 5.0\n\
         g 96 0.0\n\
         y 4 n\n\
         I 1.54\n\
         a 90.000000 1.00000000 0 24 48 72 G Set girdle thickness\n\
         a 0.000000 1.00000000 0 G Set stone size\n\
         a -0.000000 1.00000000 0 G Set stone size\n";
    let record = record_with("cube.asc", ASC.as_bytes().to_vec());

    let planes = resolve_catalogue_planes(&record);
    assert_eq!(planes.fidelity(), GeometryFidelity::Measured);
    assert_eq!(
        planes.planes.len() - planes.preform_plane_count,
        6,
        "the cube's facets after the preform's planes"
    );

    let Measurement::Done(measured) = measure_record(&record) else {
        panic!("the cube is measured");
    };
    assert_eq!(measured.stored.source, SolidExtentsSource::DesignFile);
    let extents = measured.stored.extents.expect("the facet planes close");
    assert!((extents.volume - 8.0).abs() < 1e-4, "{}", extents.volume);
}

/// A record whose file gives no stone is unresolved, not a read error.
#[test]
fn a_record_whose_file_does_not_solve_is_unresolved_and_not_unreadable() {
    use super::{Loaded, MeasurementRevision, measured_entry};
    use crate::gui::batch::test_records::angle_table_record;

    let epoch = MeasurementRevision {
        vault_epoch: 0,
        entry_revision: None,
    };
    let mut missing = angle_table_record();
    missing.angle_settings.clear();
    assert!(matches!(
        measured_entry(7, &missing, epoch),
        Loaded::Unresolved
    ));
    assert!(matches!(
        measured_entry(7, &angle_table_record(), epoch),
        Loaded::Ready { .. }
    ));
}

/// Each geometry fidelity maps to its own scan outcome. Measured and
/// schedule geometry are measured; an unresolved concave design and any other approximate
/// stand-in (a missing schedule, a recovered file) are never measured, each with its own variant
/// and its reason.
#[test]
fn each_geometry_fidelity_maps_to_its_own_measurement() {
    use super::{Measurement, unresolved_measurement};
    use crate::gui::{
        batch::test_records::{angle_table_record, design_file_text, record_with},
        editor::{GeometryFidelity, resolve_catalogue_planes},
    };
    use pleochroma_cut_core::material::MaterialSelection;

    let schedule = resolve_catalogue_planes(&angle_table_record());
    assert_eq!(schedule.fidelity(), GeometryFidelity::Schedule);
    assert!(unresolved_measurement(&schedule).is_none());

    let text = design_file_text(MaterialSelection::none(), None, None);
    let measured = resolve_catalogue_planes(&record_with("flat.psdd", text.into_bytes()));
    assert_eq!(measured.fidelity(), GeometryFidelity::Measured);
    assert!(unresolved_measurement(&measured).is_none());

    let mut missing = angle_table_record();
    missing.angle_settings.clear();
    let placeholder = resolve_catalogue_planes(&missing);
    assert!(matches!(
        unresolved_measurement(&placeholder),
        Some(Measurement::RecoveryUnresolved(reason)) if reason.contains("no usable cutting instructions")
    ));

    let mut concave = schedule;
    concave.concave_error = Some("tier C1 meets nothing".to_owned());
    assert!(matches!(
        unresolved_measurement(&concave),
        Some(Measurement::ConcaveUnresolved(reason)) if reason == "tier C1 meets nothing"
    ));
}

fn extents() -> SolidExtents {
    SolidExtents {
        width_caliper: 1.0,
        length_caliper: 1.5,
        width_axis: 1.0,
        length_axis: 1.5,
        height: 0.7,
        volume: 0.9,
    }
}

fn row(source: SolidExtentsSource, usable: bool) -> StoredSolidExtents {
    StoredSolidExtents {
        extents: usable.then(extents),
        source,
    }
}

fn hull() -> SolidHull {
    SolidHull {
        vertices: vec![[0.0, 0.0, 0.0]; 4],
    }
}

#[test]
fn a_design_without_any_row_needs_a_full_scan() {
    let (missing, outlines_only) = ids_needing_scan(&[1, 2], &BTreeMap::new(), &BTreeMap::new());
    assert_eq!(missing, vec![1, 2]);
    assert!(!outlines_only);
}

#[test]
fn a_design_file_row_without_a_hull_needs_an_outline_scan() {
    let extents_map = BTreeMap::from([(7, row(SolidExtentsSource::DesignFile, true))]);
    let (missing, outlines_only) = ids_needing_scan(&[7], &extents_map, &BTreeMap::new());
    assert_eq!(missing, vec![7]);
    assert!(outlines_only);

    let hulls = BTreeMap::from([(7, hull())]);
    let (missing, outlines_only) = ids_needing_scan(&[7], &extents_map, &hulls);
    assert_eq!(missing, Vec::<i64>::new());
    assert!(!outlines_only, "nothing to scan is not an outline scan");
}

#[test]
fn unbounded_and_angle_table_rows_never_get_a_hull_so_are_not_rescanned() {
    let extents_map = BTreeMap::from([
        (1, row(SolidExtentsSource::Unbounded, false)),
        (2, row(SolidExtentsSource::AngleTable, true)),
        (3, row(SolidExtentsSource::DesignFile, false)),
    ]);
    let (missing, outlines_only) = ids_needing_scan(&[1, 2, 3], &extents_map, &BTreeMap::new());
    assert_eq!(missing, Vec::<i64>::new());
    assert!(!outlines_only);
}

#[test]
fn a_mixed_set_is_a_full_scan_of_exactly_the_missing_ids() {
    let extents_map = BTreeMap::from([
        (1, row(SolidExtentsSource::DesignFile, true)),
        (2, row(SolidExtentsSource::DesignFile, true)),
        (3, row(SolidExtentsSource::Unbounded, false)),
    ]);
    let hulls = BTreeMap::from([(1, hull())]);
    let (missing, outlines_only) = ids_needing_scan(&[1, 2, 3, 4], &extents_map, &hulls);
    assert_eq!(missing, vec![2, 4]);
    assert!(!outlines_only, "id 4 has no extents at all");
}
