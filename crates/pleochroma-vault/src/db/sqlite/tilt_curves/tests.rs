//! Tests of the tilt-curve store and of the staleness scan over it.

use super::*;
use crate::model::{
    entry::FacetingDiagramEntry,
    tilt_curves::{
        AxisTiltCurves, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS, TILT_FIGURE_MODEL,
    },
};

use crate::db::sqlite::tests::fixtures::{TempDb, temp_db};

mod figure_model;

fn temp_db_with_one_entry() -> (TempDb, i64) {
    let db = temp_db("tilt_curves");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Tilt Curve Test".to_string(),
                url: "local://tilt-curve-test.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    (db, entry_id)
}

use super::flat_tilt_curves as flat_curves;

/// The fingerprint every test sweep is stored with.
const FINGERPRINT: &str = "test-fingerprint";

/// The upsert text is built once and shared, so every save prepares the same cached
/// statement instead of formatting and parsing a new text.
#[test]
fn the_upsert_text_is_built_once() {
    assert!(std::ptr::eq(upsert_sql(), upsert_sql()));
}

/// Saves `curves` from the design's CURRENT revision, as a sweep that raced with no
/// other writer would.
fn save_current(db: &Database, entry_id: i64, curves: &TiltPerformanceCurves, at: i64) {
    let revision = db.entry_updated_at(entry_id).unwrap();
    assert!(
        db.save_tilt_curves(
            entry_id,
            curves,
            at,
            FINGERPRINT,
            TILT_FIGURE_MODEL,
            revision
        )
        .unwrap(),
        "a write at the current revision must be stored"
    );
}

/// Marks `entry_id`'s row as one of the current figure model again, after a test wrote its
/// `curves` by hand (which clears the stamp).
fn stamp_current(db: &Database, entry_id: i64) {
    db.conn
        .execute(
            "UPDATE diagram_tilt_curves SET figure_model = ?2 WHERE entry_id = ?1",
            params![entry_id, TILT_FIGURE_MODEL],
        )
        .unwrap();
}

/// Advances `entry_id`'s revision stamp, as a re-import or metadata edit does.
fn bump_revision(db: &Database, entry_id: i64) {
    db.conn
        .execute(
            "UPDATE diagram_entries SET updated_at = COALESCE(updated_at, 0) + 1 WHERE id = ?1",
            params![entry_id],
        )
        .unwrap();
}

#[test]
fn a_design_with_no_curves_reports_absence_consistently() {
    let (db, entry_id) = temp_db_with_one_entry();
    assert_eq!(db.get_tilt_curves(entry_id).unwrap(), None);
    assert!(!db.has_tilt_curves(entry_id).unwrap());
}

#[test]
fn save_then_get_round_trips_the_full_curve_record() {
    let (db, entry_id) = temp_db_with_one_entry();
    let curves = flat_curves(55.0);
    save_current(&db, entry_id, &curves, 1_700_000_000);

    let loaded = db.get_tilt_curves(entry_id).unwrap().unwrap();
    assert_eq!(loaded, curves);
    assert!(db.has_tilt_curves(entry_id).unwrap());
    // The graph-image column is never written.
    let image: Option<Vec<u8>> = db
        .conn
        .query_row(
            "SELECT curve_image FROM diagram_tilt_curves WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(image, None);
}

#[test]
fn save_tilt_curves_writes_every_derived_global_extreme_column() {
    let (db, entry_id) = temp_db_with_one_entry();
    let curves = flat_curves(42.0);
    save_current(&db, entry_id, &curves, 1);

    // Flat data at 42.0 everywhere: every global min/max, for every metric, must
    // read back as exactly 42.0.
    for (metric, extreme) in all_global_extreme_columns() {
        let column = global_extreme_column_name(metric, extreme);
        let value: f64 = db
            .conn
            .query_row(
                &format!("SELECT {column} FROM diagram_tilt_curves WHERE entry_id = ?1"),
                params![entry_id],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("column {column} missing or unreadable: {e}"));
        assert!(
            (value - 42.0).abs() < 1e-4,
            "{column} was {value}, expected 42.0"
        );
    }
}

#[test]
fn save_tilt_curves_overwrites_a_previous_generation_for_the_same_design() {
    let (db, entry_id) = temp_db_with_one_entry();
    save_current(&db, entry_id, &flat_curves(10.0), 1);
    save_current(&db, entry_id, &flat_curves(90.0), 2);

    let loaded = db.get_tilt_curves(entry_id).unwrap().unwrap();
    assert_eq!(loaded, flat_curves(90.0));
    let global_max: f64 = db
        .conn
        .query_row(
            "SELECT perf_brilliance_global_max FROM diagram_tilt_curves WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!((global_max - 90.0).abs() < 1e-4);
}

#[test]
fn save_tilt_curves_global_extremes_span_the_whole_ramp() {
    let (db, entry_id) = temp_db_with_one_entry();
    // Ramp brilliance from 0 (index 0, tilt -90) to 180 (index 180, tilt +90).
    let mut axis = AxisTiltCurves {
        brilliance_pct: [0.0; TILT_CURVE_POINTS_PER_AXIS],
        extinction_pct: [0.0; TILT_CURVE_POINTS_PER_AXIS],
        windowing_pct: [0.0; TILT_CURVE_POINTS_PER_AXIS],
    };
    for (i, sample) in axis.brilliance_pct.iter_mut().enumerate() {
        *sample = i as f32;
    }
    let curves = TiltPerformanceCurves {
        axes: [axis; TILT_CURVE_AXIS_COUNT],
    };
    save_current(&db, entry_id, &curves, 1);

    let global_min: f64 = db
        .conn
        .query_row(
            "SELECT perf_brilliance_global_min FROM diagram_tilt_curves WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .unwrap();
    let global_max: f64 = db
        .conn
        .query_row(
            "SELECT perf_brilliance_global_max FROM diagram_tilt_curves WHERE entry_id = ?1",
            params![entry_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        (global_min - 0.0).abs() < 1e-4,
        "global_min was {global_min}"
    );
    assert!(
        (global_max - 180.0).abs() < 1e-4,
        "global_max was {global_max}"
    );

    // Sanity: the in-memory computation this table is derived from agrees.
    let extremes = curves.global_extremes();
    assert!((f64::from(extremes.brilliance.min) - global_min).abs() < 1e-4);
    assert!((f64::from(extremes.brilliance.max) - global_max).abs() < 1e-4);
}

#[test]
fn entry_ids_missing_tilt_curves_excludes_generated_and_ignored_entries() {
    let (db, entry_id) = temp_db_with_one_entry();
    let generated_entry = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Has Curves".to_string(),
                url: "local://has-curves.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    save_current(&db, generated_entry, &flat_curves(10.0), 1);
    let ignored_entry = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Ignored".to_string(),
                url: "local://ignored.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .unwrap();
    db.set_diagram_ignored(ignored_entry, true).unwrap();

    let missing = db
        .entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
        .unwrap();
    assert_eq!(missing, vec![entry_id]);
}

/// A sweep made with other parameters (or before fingerprints existed) is listed as
/// missing; one made with the current parameters is not.
#[test]
fn entry_ids_missing_tilt_curves_lists_a_row_whose_fingerprint_differs() {
    let (db, entry_id) = temp_db_with_one_entry();
    save_current(&db, entry_id, &flat_curves(10.0), 1);

    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
            .unwrap(),
        Vec::<i64>::new()
    );
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| "other-fingerprint".to_string())
            .unwrap(),
        vec![entry_id]
    );

    db.conn
        .execute(
            "UPDATE diagram_tilt_curves SET params_fingerprint = NULL WHERE entry_id = ?1",
            params![entry_id],
        )
        .unwrap();
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
            .unwrap(),
        vec![entry_id]
    );
}

/// The material handed to the fingerprint function is the design's persisted
/// `preview_material`, read from `diagram_previews`.
#[test]
fn entry_ids_missing_tilt_curves_hands_the_persisted_material_to_the_fingerprint_function() {
    let (db, entry_id) = temp_db_with_one_entry();
    let candidates = [crate::model::material_match::RiPresetCandidate {
        name: "Sapphire".to_string(),
        refractive_index: 1.762,
    }];
    let mut rng = || -> f64 { panic!("single match, must not be called") };
    db.ensure_preview_material(entry_id, 1.762, &candidates, 0.01, &mut rng)
        .unwrap();
    let revision = db.entry_updated_at(entry_id).unwrap();
    db.save_tilt_curves(
        entry_id,
        &flat_curves(10.0),
        1,
        "material=Sapphire",
        TILT_FIGURE_MODEL,
        revision,
    )
    .unwrap();

    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, state| {
            format!("material={}", state.name.as_deref().unwrap_or("none"))
        })
        .unwrap(),
        Vec::<i64>::new()
    );

    // The size and the source of the persisted state reach the function too.
    db.set_preview_material(
        entry_id,
        "Sapphire",
        Some(9.0),
        crate::model::preview::PreviewMaterialSource::DesignFile,
    )
    .unwrap();
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, state| {
            format!(
                "material={}{}",
                state.name.as_deref().unwrap_or("none"),
                state
                    .girdle_mm
                    .map_or_else(String::new, |mm| format!(";size={mm}"))
            )
        })
        .unwrap(),
        vec![entry_id],
        "a sweep stored without the design's size is outdated"
    );
}

/// The refuse path: a sweep whose design changed while it was being computed must
/// not overwrite anything.
#[test]
fn save_tilt_curves_refuses_a_write_after_the_design_changed() {
    let (db, entry_id) = temp_db_with_one_entry();
    save_current(&db, entry_id, &flat_curves(10.0), 10);

    let read_before_sweep = db.entry_updated_at(entry_id).unwrap();
    bump_revision(&db, entry_id);
    let stored = db
        .save_tilt_curves(
            entry_id,
            &flat_curves(90.0),
            20,
            FINGERPRINT,
            TILT_FIGURE_MODEL,
            read_before_sweep,
        )
        .unwrap();
    assert!(!stored, "the stale sweep must be refused");
    assert_eq!(
        db.get_tilt_curves(entry_id).unwrap().unwrap(),
        flat_curves(10.0),
        "the old curves stay"
    );

    // Reading the revision again and sweeping afresh is accepted.
    save_current(&db, entry_id, &flat_curves(90.0), 30);
    assert_eq!(
        db.get_tilt_curves(entry_id).unwrap().unwrap(),
        flat_curves(90.0)
    );
}

/// A refused first write leaves no row behind, so the design still counts as
/// missing its curves.
#[test]
fn a_refused_first_write_creates_no_row() {
    let (db, entry_id) = temp_db_with_one_entry();
    let read_before_sweep = db.entry_updated_at(entry_id).unwrap();
    bump_revision(&db, entry_id);

    assert!(
        !db.save_tilt_curves(
            entry_id,
            &flat_curves(1.0),
            5,
            FINGERPRINT,
            TILT_FIGURE_MODEL,
            read_before_sweep
        )
        .unwrap()
    );
    assert!(!db.has_tilt_curves(entry_id).unwrap());
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
            .unwrap(),
        vec![entry_id]
    );
}

/// `None` is the legacy "never stamped" revision: it matches a `NULL`
/// `updated_at` and nothing else.
#[test]
fn a_null_revision_matches_only_an_expected_none() {
    let (db, entry_id) = temp_db_with_one_entry();
    db.conn
        .execute(
            "UPDATE diagram_entries SET updated_at = NULL WHERE id = ?1",
            params![entry_id],
        )
        .unwrap();

    assert!(
        !db.save_tilt_curves(
            entry_id,
            &flat_curves(1.0),
            1,
            FINGERPRINT,
            TILT_FIGURE_MODEL,
            Some(7)
        )
        .unwrap()
    );
    assert!(
        db.save_tilt_curves(
            entry_id,
            &flat_curves(1.0),
            1,
            FINGERPRINT,
            TILT_FIGURE_MODEL,
            None
        )
        .unwrap()
    );
}

#[test]
fn save_tilt_curves_for_a_deleted_entry_writes_nothing() {
    let (db, entry_id) = temp_db_with_one_entry();
    let revision = db.entry_updated_at(entry_id).unwrap();
    db.delete_diagram_entry(entry_id).unwrap();

    assert!(
        !db.save_tilt_curves(
            entry_id,
            &flat_curves(1.0),
            1,
            FINGERPRINT,
            TILT_FIGURE_MODEL,
            revision
        )
        .unwrap()
    );
    assert!(!db.has_tilt_curves(entry_id).unwrap());
}

/// A record with a non-finite sample could not be decoded again, so it is never
/// stored.
#[test]
fn save_tilt_curves_rejects_a_non_finite_sample() {
    let (db, entry_id) = temp_db_with_one_entry();
    let mut curves = flat_curves(10.0);
    curves.axes[2].extinction_pct[17] = f32::NAN;
    let revision = db.entry_updated_at(entry_id).unwrap();

    assert!(
        db.save_tilt_curves(
            entry_id,
            &curves,
            1,
            FINGERPRINT,
            TILT_FIGURE_MODEL,
            revision
        )
        .is_err()
    );
    assert!(!db.has_tilt_curves(entry_id).unwrap());
}

/// The row survives a `diagram_details` re-sync and is removed with its entry. See
/// `Database::migrate_diagram_tilt_curves_table` for why it is keyed by `entry_id`.
#[test]
fn tilt_curve_row_survives_a_diagram_details_re_sync_but_not_entry_deletion() {
    let (db, entry_id) = temp_db_with_one_entry();
    // A first import, then the curves.
    db.save_diagram_detail(
        &crate::model::detail::FacetingDiagramDetail::default(),
        entry_id,
    )
    .unwrap();
    save_current(&db, entry_id, &flat_curves(50.0), 1);

    // A re-sync deletes and reinserts `diagram_details` for this entry; the curves are
    // keyed by `entry_id`, so they stay.
    db.save_diagram_detail(
        &crate::model::detail::FacetingDiagramDetail::default(),
        entry_id,
    )
    .unwrap();
    assert!(db.has_tilt_curves(entry_id).unwrap());

    db.delete_diagram_entry(entry_id).unwrap();
    assert!(!db.has_tilt_curves(entry_id).unwrap());
}

fn windowing_at_most(limit: f32) -> PerformanceFilter {
    use crate::model::performance::{PerformanceAggregate, PerformanceBound, PerformanceMetric};
    PerformanceFilter::new(
        PerformanceMetric::Windowing,
        PerformanceBound::AtMost(limit),
        45.0,
        PerformanceAggregate::Worst,
    )
    .unwrap()
}

/// The in-place check says `None` without curves, and otherwise what decoding says.
#[test]
fn tilt_curves_match_reads_the_stored_bytes_and_reports_absence() {
    let (db, entry_id) = temp_db_with_one_entry();
    assert_eq!(
        db.tilt_curves_match(entry_id, &[windowing_at_most(20.0)])
            .unwrap(),
        None
    );
    save_current(&db, entry_id, &flat_curves(10.0), 1);
    assert_eq!(
        db.tilt_curves_match(entry_id, &[windowing_at_most(20.0)])
            .unwrap(),
        Some(true)
    );
    assert_eq!(
        db.tilt_curves_match(entry_id, &[windowing_at_most(5.0)])
            .unwrap(),
        Some(false)
    );
    // A NULL blob is "no curves", like a missing row.
    db.conn
        .execute(
            "UPDATE diagram_tilt_curves SET curves = NULL WHERE entry_id = ?1",
            params![entry_id],
        )
        .unwrap();
    stamp_current(&db, entry_id);
    assert_eq!(
        db.tilt_curves_match(entry_id, &[windowing_at_most(20.0)])
            .unwrap(),
        None
    );
}

/// A search with a tilt-performance filter asks every candidate through ONE cached
/// statement. The statement the cache holds has run once per candidate; a read that prepared a
/// new statement each time would leave the cached one unused, with a run count of zero.
#[test]
fn every_candidate_of_a_tilt_filter_search_runs_one_cached_read_statement() {
    use rusqlite::StatementStatus;

    let (db, entry_id) = temp_db_with_one_entry();
    save_current(&db, entry_id, &flat_curves(10.0), 1);
    let candidates = 5;
    for _ in 0..candidates {
        assert_eq!(
            db.tilt_curves_match(entry_id, &[windowing_at_most(20.0)])
                .unwrap(),
            Some(true)
        );
    }
    let cached = db
        .conn
        .prepare_cached(CurveStamp::Column.read_curves_sql())
        .expect("the read is in the cache");
    assert_eq!(cached.get_status(StatementStatus::Run), candidates);
}

/// A blob of another length is an error for the search (which logs it and skips the
/// design), and the scan lists the design for a new sweep although its stamp and
/// fingerprint are current; the new sweep overwrites the row.
#[test]
fn a_blob_of_the_wrong_length_is_listed_for_a_new_sweep() {
    let (db, entry_id) = temp_db_with_one_entry();
    save_current(&db, entry_id, &flat_curves(10.0), 1);
    assert!(
        db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
            .unwrap()
            .is_empty(),
        "a current record is not listed"
    );

    db.conn
        .execute(
            "UPDATE diagram_tilt_curves SET curves = ?2 WHERE entry_id = ?1",
            params![entry_id, vec![0_u8; 4]],
        )
        .unwrap();
    stamp_current(&db, entry_id);
    assert!(
        db.tilt_curves_match(entry_id, &[windowing_at_most(20.0)])
            .is_err()
    );
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
            .unwrap(),
        vec![entry_id]
    );

    save_current(&db, entry_id, &flat_curves(10.0), 2);
    assert!(
        db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
            .unwrap()
            .is_empty(),
        "the new sweep's record is not listed"
    );
}

/// A record of the right length that holds a non-finite sample is listed for a new sweep,
/// because the search can never read it; a new sweep overwrites it.
#[test]
fn a_blob_with_a_non_finite_sample_is_listed_for_a_new_sweep() {
    let (db, entry_id) = temp_db_with_one_entry();
    save_current(&db, entry_id, &flat_curves(10.0), 1);
    let mut bytes = flat_curves(10.0).to_bytes();
    // The last sample, outside every filter's window.
    let at = bytes.len() - 4;
    bytes[at..].copy_from_slice(&f32::NAN.to_le_bytes());
    assert_eq!(bytes.len(), TILT_CURVE_BLOB_BYTES);
    db.conn
        .execute(
            "UPDATE diagram_tilt_curves SET curves = ?2 WHERE entry_id = ?1",
            params![entry_id, bytes],
        )
        .unwrap();
    stamp_current(&db, entry_id);
    assert!(
        db.get_tilt_curves(entry_id).is_err(),
        "the record does not decode"
    );
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
            .unwrap(),
        vec![entry_id]
    );

    save_current(&db, entry_id, &flat_curves(10.0), 2);
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|_, _| FINGERPRINT.to_string())
            .unwrap(),
        [] as [i64; 0]
    );
}

/// The fingerprint function gets the design's id.
#[test]
fn the_fingerprint_function_gets_the_entry_id() {
    let (db, entry_id) = temp_db_with_one_entry();
    let wanted = format!("id={entry_id}");
    db.save_tilt_curves(
        entry_id,
        &flat_curves(10.0),
        1,
        &wanted,
        TILT_FIGURE_MODEL,
        db.entry_updated_at(entry_id).unwrap(),
    )
    .unwrap();
    assert!(
        db.entry_ids_missing_tilt_curves_with(|id, _| format!("id={id}"))
            .unwrap()
            .is_empty(),
        "a record with the wanted fingerprint is not listed"
    );
    assert_eq!(
        db.entry_ids_missing_tilt_curves_with(|id, _| format!("other={id}"))
            .unwrap(),
        vec![entry_id]
    );
}
