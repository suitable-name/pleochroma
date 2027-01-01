//! Shape classification from the girdle outline, and the concave rows of a design file.

use super::{
    super::{
        foreign::test_gem::{SYNTHETIC_GEM_TIERS, encode_gem},
        measure::{apply_concave_rows, apply_measured_metadata, classify_shape},
        pipeline::import_path,
    },
    foreign_formats::round_brilliant_gcs,
};
use crate::gui::library::local::helpers::test_support::{
    VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
};
use pleochroma::geometry::cuts::StandardGemCuts;
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, design_to_string},
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{detail::FacetingDiagramDetail, file::AttachedFile, filter::RangeFilter},
};

/// The design file text of the concave fixture, or of its flat stone when `concave` is off.
fn fixture_text(concave: bool) -> String {
    let mut design = Design::concave_fixture();
    if !concave {
        design.concave_tiers.clear();
    }
    design_to_string(&design, None, &DesignExtras::default()).expect("serializes")
}

/// The schedule `ring.gem`.
fn ring_gem() -> Vec<u8> {
    encode_gem(SYNTHETIC_GEM_TIERS, 96, "Ring")
}

/// The built-in standard round brilliant has 16 girdle facets, so the outline rule must
/// call it Round.
#[test]
fn classify_shape_calls_the_standard_round_brilliant_round() {
    let planes = StandardGemCuts::standard_round_brilliant();
    assert_eq!(
        classify_shape(&planes, 1.0).as_deref(),
        Some("Round"),
        "16 girdle facets at lw == 1.0 must classify as Round"
    );
}

/// The stored shape comes from the girdle outline, whatever `y` line the schedule has.
#[test]
fn the_outline_decides_the_shape_and_not_the_declared_symmetry() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let asc = pleochroma_cut_core::catalogue_asc(&design, None, None)
        .expect("writes")
        .asc_text;
    assert!(asc.contains("\ny 8 y"), "{asc}");
    let dir = temp_dir_for_test("outline_shape");
    std::fs::write(dir.join("a.asc"), &asc).expect("write a.asc");
    let second = asc.replace("\ny 8 y", "\nH Second outline\ny 3 n");
    std::fs::write(dir.join("b.asc"), second).expect("write b.asc");
    let db = open_temp_db(temp_db_path_for_test("outline_shape"));

    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(
        outcome.report.imported_ids().len(),
        2,
        "{}",
        outcome.report.summary()
    );

    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for (name, order) in [("a.asc", "8"), ("b.asc", "3")] {
        let id = conn
            .local_entry_id_for_file_name(name)
            .expect("lookup")
            .expect("the row exists");
        let full = conn
            .get_diagram_full(id)
            .expect("query")
            .expect("the row");
        assert_eq!(full.shape.as_deref(), Some("Round"), "{name}");
        assert_eq!(full.symmetry_order.as_deref(), Some(order), "{name}");
    }
    drop(conn);
}

/// An elongated stone is never guessed at, however round its outline looks.
///
/// Oval, Marquise and Pear cannot be told apart by side count alone, so the answer is no shape
/// rather than a confident wrong one.
#[test]
fn classify_shape_refuses_to_guess_for_an_elongated_outline() {
    let planes = StandardGemCuts::standard_round_brilliant();
    assert_eq!(
        classify_shape(&planes, 1.6),
        None,
        "a 1.6 length/width ratio must not be classified Round"
    );
}

/// No girdle facets at all (or too few to be confident) yields no shape rather
/// than a panic or a default.
#[test]
fn classify_shape_returns_none_without_a_usable_girdle() {
    assert_eq!(classify_shape(&[], 1.0), None);
}

/// The concave tiers are read from the parsed structure, not from the literal text
/// `[[concave_tiers]]`: a valid spaced table `[[ concave_tiers ]]` records its tiers too.
/// A truly flat design has none.
#[test]
fn a_spaced_concave_tiers_table_is_still_recorded_and_a_flat_design_has_none() {
    let design = Design::concave_fixture();
    let text = design_to_string(&design, None, &DesignExtras::default()).expect("serializes");
    assert!(
        text.contains("[[concave_tiers]]"),
        "the fixture writes the plain spelling"
    );
    let spaced = text.replace("[[concave_tiers]]", "[[ concave_tiers ]]");
    let mut imported =
        pleochroma_vault::local::import_native_design("spaced.psdd", spaced.as_bytes())
            .expect("imports");
    apply_measured_metadata(&mut imported.detail);
    assert_eq!(imported.detail.concave_tiers, 2);
    assert_eq!(imported.detail.concave_facets, 8 + 4);

    let mut flat_design = Design::concave_fixture();
    flat_design.concave_tiers.clear();
    let flat = design_to_string(&flat_design, None, &DesignExtras::default()).expect("serializes");
    let mut flat_import =
        pleochroma_vault::local::import_native_design("flat.psdd", flat.as_bytes())
            .expect("imports");
    apply_measured_metadata(&mut flat_import.detail);
    assert_eq!(flat_import.detail.concave_tiers, 0);
    assert!(
        flat_import
            .detail
            .angle_settings_table
            .iter()
            .all(|r| r.tool.is_none())
    );
}

/// Saving a design with concave tiers records them on the catalogue row.
///
/// That covers the tier count, the placement count and the tool rows, which the `has_concave`
/// filter and the library's second line read. The flat rows stay the only measured ones.
#[test]
fn saving_the_concave_fixture_records_its_concave_tiers_and_tool_lines() {
    let design = Design::concave_fixture();
    let text = design_to_string(&design, None, &DesignExtras::default()).expect("serializes");
    let mut imported =
        pleochroma_vault::local::import_native_design("fixture.psdd", text.as_bytes())
            .expect("imports");
    let flat_rows = imported.detail.angle_settings_table.len();
    apply_measured_metadata(&mut imported.detail);
    let detail = &imported.detail;
    assert_eq!(detail.concave_tiers, 2);
    assert_eq!(detail.concave_facets, 8 + 4);
    assert_eq!(detail.angle_settings_table.len(), flat_rows + 2);
    let tools: Vec<_> = detail
        .angle_settings_table
        .iter()
        .filter(|r| r.tool.is_some())
        .collect();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0].facet, "Groove");
    assert_eq!(tools[0].tool.as_deref(), Some("CYL"));
    assert_eq!(
        tools[0].tool_line.as_deref(),
        Some(
            design.concave_tiers[0]
                .second_line_fields()
                .join("  ")
                .as_str()
        )
    );
    // The shape and volume are those of the flat stone under the grooves.
    let mut flat =
        pleochroma_vault::local::import_native_design("flat.psdd", fixture_text(false).as_bytes())
            .expect("imports");
    apply_measured_metadata(&mut flat.detail);
    assert_eq!(detail.shape, flat.detail.shape);
    assert_eq!(detail.volume, flat.detail.volume);
    // Running it again must not duplicate the rows.
    let mut again = imported.detail.clone();
    apply_measured_metadata(&mut again);
    assert_eq!(again.angle_settings_table.len(), flat_rows + 2);
    assert_eq!(again.shape, flat.detail.shape);
    assert_eq!(again.volume, flat.detail.volume);

    let db = Database::new(Some(":memory:")).expect("db");
    let id = db
        .save_design(&imported.entry, &imported.detail, "local-import")
        .expect("saves");
    let range = RangeFilter {
        has_concave: Some(true),
        ..Default::default()
    };
    let hits = db
        .search_diagrams("", None, None, &range)
        .expect("searches");
    assert!(hits.iter().any(|h| h.id == id), "has_concave must match");
    assert_eq!(db.entry_concave_tiers(id).expect("count"), 2);
}

/// The concave rows are read after every attachment is in place, for all three schedule
/// kinds.
#[test]
fn a_gem_and_a_gcs_with_a_concave_design_file_beside_them_record_its_concave_tiers() {
    let schedules = [
        ("ring.gem", ring_gem()),
        ("ring.gcs", round_brilliant_gcs(&[]).into_bytes()),
        ("ring.asc", VALID_ASC.as_bytes().to_vec()),
    ];
    for (number, (name, bytes)) in schedules.into_iter().enumerate() {
        let dir = temp_dir_for_test(&format!("concave_beside_{number}"));
        std::fs::write(dir.join(name), bytes).expect("write the schedule");
        std::fs::write(dir.join("ring.psdd"), fixture_text(true)).expect("write ring.psdd");
        let db = open_temp_db(temp_db_path_for_test(&format!("concave_beside_{number}")));

        let outcome = import_path(&db, &dir, false, |_| {});
        assert_eq!(outcome.report.imported_ids().len(), 1, "{name}: {}", outcome.report.summary());
        let id = outcome.report.imported_ids()[0];
        let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(conn.entry_concave_tiers(id).expect("count"), 2, "{name}");
        let table = conn
            .get_diagram_full(id)
            .expect("reads")
            .expect("exists")
            .angle_settings;
        let first_tool = table
            .iter()
            .position(|row| row.tool.is_some())
            .expect("a tool row");
        assert_eq!(table.len() - first_tool, 2, "{name}: the flat rows come first");
        assert!(table[first_tool..].iter().all(|row| row.tool.is_some()));
        assert_eq!(table[first_tool].facet, "Groove", "{name}");
        assert_eq!(table[first_tool].tool.as_deref(), Some("CYL"), "{name}");
        let range = RangeFilter {
            has_concave: Some(true),
            ..Default::default()
        };
        let hits = conn.search_diagrams("", None, None, &range).expect("searches");
        assert!(hits.iter().any(|hit| hit.id == id), "{name}");
        drop(conn);
    }
}

#[test]
fn a_schedule_with_a_flat_or_without_a_design_file_has_no_concave_rows() {
    for (number, design_file) in [None, Some(fixture_text(false))].into_iter().enumerate() {
        let dir = temp_dir_for_test(&format!("concave_none_{number}"));
        std::fs::write(dir.join("ring.gem"), ring_gem()).expect("write ring.gem");
        if let Some(text) = design_file {
            std::fs::write(dir.join("ring.psdd"), text).expect("write ring.psdd");
        }
        let db = open_temp_db(temp_db_path_for_test(&format!("concave_none_{number}")));

        let outcome = import_path(&db, &dir, false, |_| {});
        assert!(!outcome.report.has_failures(), "{}", outcome.report.summary());
        assert!(!outcome.report.had_notes(), "{}", outcome.report.summary());
        let id = outcome.report.imported_ids()[0];
        let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(conn.entry_concave_tiers(id).expect("count"), 0);
        let table = conn
            .get_diagram_full(id)
            .expect("reads")
            .expect("exists")
            .angle_settings;
        assert!(table.iter().all(|row| row.tool.is_none()));
        drop(conn);
    }

    let mut detail = FacetingDiagramDetail {
        attached_files: vec![AttachedFile {
            name: "x.psdd".to_owned(),
            url: String::new(),
            content: vec![0xFF],
        }],
        concave_tiers: 2,
        ..FacetingDiagramDetail::default()
    };
    assert_eq!(
        apply_concave_rows(&mut detail),
        Err("the design file is not UTF-8 text; no concave tiers recorded".to_owned())
    );
    assert_eq!(detail.concave_tiers, 0);
}

/// A design stored without its concave tiers is repaired by importing its files again, and
/// keeps its picture.
#[test]
fn importing_the_same_files_again_adds_missing_concave_rows_and_keeps_the_pictures() {
    let dir = temp_dir_for_test("concave_repair");
    std::fs::write(dir.join("ring.gem"), ring_gem()).expect("write ring.gem");
    std::fs::write(dir.join("ring.psdd"), fixture_text(true)).expect("write ring.psdd");
    let db = open_temp_db(temp_db_path_for_test("concave_repair"));
    let id = import_path(&db, &dir, false, |_| {}).report.imported_ids()[0];

    rusqlite::Connection::open(db.path())
        .expect("opens")
        .execute_batch(
            "DELETE FROM angle_settings WHERE tool IS NOT NULL;
             UPDATE diagram_details SET concave_tiers = 0, concave_facets = 0;",
        )
        .expect("strips the concave tiers");
    {
        let conn: std::sync::MutexGuard<'_, Database> =
            db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let revision = conn.entry_updated_at(id).expect("revision");
        conn.save_preview_images(id, Some(&[1]), None, 5, "fp", revision)
            .expect("picture");
    }

    let again = import_path(&db, &dir, false, |_| {});
    assert_eq!(again.report.imported_ids(), vec![id], "{}", again.report.summary());
    assert_eq!(again.report.unchanged_ids(), [] as [i64; 0]);
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let table = conn
        .get_diagram_full(id)
        .expect("reads")
        .expect("exists")
        .angle_settings;
    assert_eq!(table.iter().filter(|row| row.tool.is_some()).count(), 2);
    assert_eq!(conn.entry_concave_tiers(id).expect("count"), 2);
    assert_eq!(
        conn.get_preview_images(id).expect("picture").generated_at,
        Some(5)
    );
    drop(conn);
}
