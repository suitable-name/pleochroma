use super::super::Database;
use crate::model::{
    detail::FacetingDiagramDetail,
    entry::FacetingDiagramEntry,
    preview::{PreviewMaterialSource, PreviewMaterialState, UnresolvedMaterial},
    ri_range::StoredRiRange,
    tilt_curves::{
        AxisTiltCurves, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS, TILT_FIGURE_MODEL,
        TiltPerformanceCurves,
    },
};

fn entry(db: &Database, name: &str, index: Option<&str>) -> i64 {
    let id = db.save_diagram_entry(&FacetingDiagramEntry {
        title: name.to_owned(),
        url: format!("local://{name}"),
        design_id: String::new(),
    }, "local-import").expect("store entry");
    db.save_diagram_detail(&FacetingDiagramDetail {
        refractive_index: index.map(str::to_owned),
        ..FacetingDiagramDetail::default()
    }, id).expect("store detail");
    id
}

fn cache(db: &Database, id: i64, material: &str, source: PreviewMaterialSource) {
    db.set_preview_material(id, material, Some(9.0), source).expect("store material");
    let stamp = db.entry_updated_at(id).expect("entry stamp");
    assert!(db.save_preview_images(id, Some(b"front"), Some(b"top"), 1, "picture", stamp)
        .expect("store pictures"));
    let axis = AxisTiltCurves {
        brilliance_pct: [1.0; TILT_CURVE_POINTS_PER_AXIS],
        extinction_pct: [2.0; TILT_CURVE_POINTS_PER_AXIS],
        windowing_pct: [3.0; TILT_CURVE_POINTS_PER_AXIS],
    };
    let curves = TiltPerformanceCurves { axes: [axis; TILT_CURVE_AXIS_COUNT] };
    assert!(db.save_tilt_curves(id, &curves, 1, "curves", TILT_FIGURE_MODEL, stamp)
        .expect("store curves"));
    db.put_ri_range(&StoredRiRange {
        entry_id: id,
        planes_hash: 1,
        threshold_version: 1,
        n_low: Some(1.4),
        n_high: Some(1.7),
        n0_e4: Some(15_400),
    }).expect("store range");
}

fn assert_results(db: &Database, id: i64, present: bool) {
    let pictures = db.get_preview_images(id).expect("pictures");
    assert_eq!(pictures.front.is_some(), present);
    assert_eq!(pictures.top.is_some(), present);
    assert_eq!(pictures.generated_at.is_some(), present);
    assert_eq!(db.get_tilt_curves(id).expect("read curves").is_some(), present);
    assert_eq!(db.ri_range(id).expect("read range").is_some(), present);
}

#[test]
fn an_unresolved_name_is_not_read_as_the_material() {
    let db = Database::new(Some(":memory:")).expect("database");
    let id = entry(&db, "marked", None);
    let stamp = || db.entry_updated_at(id).expect("entry stamp");
    let original = stamp();
    db.set_unresolved_preview_material(id, Some("X"), "f1").expect("first mark");
    let first = stamp();
    assert_ne!(first, original);
    db.set_unresolved_preview_material(id, Some("X"), "f1").expect("repeat mark");
    assert_eq!(stamp(), first);
    db.set_unresolved_preview_material(id, Some("X"), "f2").expect("refresh fingerprint");
    assert_eq!(stamp(), first);
    assert_eq!(db.unresolved_preview_materials().expect("marked rows"), [UnresolvedMaterial {
        entry_id: id,
        name: Some("X".to_owned()),
        refractive_index: None,
        fingerprint: Some("f2".to_owned()),
    }]);
    assert_eq!(db.get_preview_material(id).expect("material"), None);
    assert_eq!(db.get_preview_images(id).expect("preview").material, None);
    assert_eq!(db.get_preview_material_state(id).expect("material state"), PreviewMaterialState {
        name: Some("X".to_owned()),
        girdle_mm: None,
        source: PreviewMaterialSource::Unresolved,
    });

    db.set_preview_material(id, "Quartz", None, PreviewMaterialSource::RefractiveIndex)
        .expect("replace mark");
    assert_eq!(db.get_preview_material(id).expect("material").as_deref(), Some("Quartz"));
    assert_eq!(
        db.unresolved_preview_materials().expect("marked rows"),
        Vec::<crate::model::preview::UnresolvedMaterial>::new()
    );

    let design = entry(&db, "design-file", None);
    cache(&db, design, "Ruby", PreviewMaterialSource::DesignFile);
    db.set_unresolved_preview_material(design, Some("Ruby"), "unusable").expect("mark design");
    assert_results(&db, design, true);
    assert_eq!(db.get_preview_images(design).expect("preview").material, None);

    let pick = entry(&db, "index-pick", Some("1.54"));
    cache(&db, pick, "Quartz", PreviewMaterialSource::RefractiveIndex);
    db.set_unresolved_preview_material(pick, None, "no material").expect("mark pick");
    assert_results(&db, pick, false);
    let marks = db.unresolved_preview_materials().expect("marked rows");
    assert_eq!(marks[1].entry_id, pick);
    assert_eq!(marks[1].name, None);
    assert_eq!(marks[1].refractive_index.as_deref(), Some("1.54"));
}

#[test]
fn the_same_mark_again_writes_nothing() {
    let path = crate::db::sqlite::tests::fixtures::temp_db_path("same_mark_again");
    let db = Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("opens");
    let id = entry(&db, "marked", None);
    let mark = |name, text| db.set_unresolved_preview_material(id, name, text);
    mark(Some("X"), "f1").expect("the mark is written");
    let second = rusqlite::Connection::open(&path).expect("a second connection opens");
    second.execute_batch("BEGIN IMMEDIATE;").expect("locks");
    mark(Some("X"), "f1").expect("nothing to write");
    second.execute_batch("ROLLBACK;").expect("unlocks");
    let marked = || db.unresolved_preview_materials().expect("the marks read");
    mark(Some("X"), "f2").expect("another text is written");
    assert_eq!(marked()[0].fingerprint.as_deref(), Some("f2"));
    mark(None, "f2").expect("another name is written");
    assert_eq!(marked()[0].name, None);
}

#[test]
fn stand_in_preview_materials_are_removed_once() {
    let db = Database::new(Some(":memory:")).expect("database");
    let no_index = entry(&db, "no-index", None);
    let invalid = entry(&db, "invalid-index", None);
    db.conn.execute("UPDATE diagram_details SET refractive_index = 'abc' WHERE entry_id = ?1", [invalid])
        .expect("legacy rows may hold malformed text");
    let stored: String = db.conn.query_row(
        "SELECT refractive_index FROM diagram_details WHERE entry_id = ?1", [invalid], |row| row.get(0),
    ).expect("legacy text");
    assert_eq!(stored, "abc");
    let good = entry(&db, "usable-index", Some("1.54"));
    let file = entry(&db, "file-material", None);
    for (id, name, source) in [
        (no_index, "Diamond", PreviewMaterialSource::RefractiveIndex),
        (invalid, "Diamond", PreviewMaterialSource::RefractiveIndex),
        (good, "Quartz", PreviewMaterialSource::RefractiveIndex),
        (file, "Ruby", PreviewMaterialSource::DesignFile),
    ] {
        cache(&db, id, name, source);
    }
    db.conn.execute(
        "UPDATE diagram_previews SET preview_material_source = NULL WHERE entry_id = ?1",
        [no_index],
    ).expect("legacy source");
    db.conn.execute("DELETE FROM library_repairs WHERE name = 'stand_in_preview_materials'", [])
        .expect("forget the repair");
    db.stand_in_preview_materials().expect("repair");
    for id in [no_index, invalid] {
        assert_eq!(db.get_preview_material_state(id).expect("material state"), PreviewMaterialState::default());
        assert_results(&db, id, false);
    }
    assert_results(&db, good, true);
    assert_results(&db, file, true);

    cache(&db, no_index, "Diamond", PreviewMaterialSource::RefractiveIndex);
    db.stand_in_preview_materials().expect("second open has nothing to repair");
    assert_results(&db, no_index, true);
    let mut statement = db.conn.prepare("SELECT name FROM library_repairs ORDER BY name").expect("markers");
    let repairs: Vec<String> = statement.query_map([], |row| row.get(0)).expect("marker rows")
        .collect::<rusqlite::Result<_>>().expect("marker names");
    assert_eq!(repairs, ["gear_twin_facets", "stand_in_preview_materials", "stored_design_files"]);
}
