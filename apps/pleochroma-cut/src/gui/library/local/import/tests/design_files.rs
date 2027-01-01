//! Import of the self-contained `.psdd` design file: stand-alone, attached to the `.asc`
//! beside it, picked directly, and its extension handling in the folder scan.

use super::{
    super::{
        confirm::count_pending_collisions, pipeline::import_path, plan::plan_import,
        scan::scan_import,
    },
    collect_import_candidates,
};
use crate::gui::library::local::helpers::test_support::{
    VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, design_to_string},
};
use pleochroma_formats::native::design::DesignMetadata;
use pleochroma_vault::local;

/// The text of a design file for the standard round brilliant.
fn design_text() -> String {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design_to_string(&design, None, &DesignExtras::default()).expect("serializes")
}

/// The attachment names and url of every imported row, sorted by url.
fn rows_of(
    db: &std::sync::Arc<std::sync::Mutex<pleochroma_vault::db::sqlite::Database>>,
    ids: &[i64],
) -> Vec<(String, Vec<String>)> {
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut rows: Vec<(String, Vec<String>)> = ids
        .iter()
        .map(|id| {
            let full = conn
                .get_diagram_full(*id)
                .expect("query must succeed")
                .expect("row must exist");
            (
                full.url,
                full.attached_files.into_iter().map(|f| f.name).collect(),
            )
        })
        .collect();
    rows.sort();
    rows
}

fn file_names(paths: &[std::path::PathBuf]) -> Vec<String> {
    let mut names: Vec<String> = paths
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names
}

/// Importing the identical file again writes nothing, so the revision loaded before it is
/// the row's revision still.
#[test]
fn an_identical_reimport_keeps_the_loaded_revision_storable() {
    use crate::gui::library::own_writes;
    let dir = temp_dir_for_test("design_again");
    std::fs::write(dir.join("again.psdd"), design_text()).expect("write again.psdd");
    let db = open_temp_db(temp_db_path_for_test("design_again"));
    let id = import_path(&db, &dir, false, |_| {}).report.imported_ids()[0];
    let from = own_writes::loaded(&db.lock().expect("lock"), id);

    let second = import_path(&db, &dir, false, |_| {});
    assert!(second.report.imported_ids().is_empty(), "{}", second.report.summary());
    assert_eq!(second.report.unchanged_ids(), vec![id], "{}", second.report.summary());
    let db = db.lock().expect("lock");
    assert_eq!(own_writes::loaded(&db, id), from, "the row was not written");
    assert!(own_writes::takes_a_result(&db, &from));
}

/// Importing the unchanged `.asc` without the `.psdd` the row holds takes nothing from the
/// row.
#[test]
fn an_unchanged_schedule_without_its_design_file_keeps_the_design_file_of_the_row() {
    use crate::gui::library::own_writes;
    let dir = temp_dir_for_test("design_dropped");
    std::fs::write(dir.join("dropped.asc"), VALID_ASC).expect("write dropped.asc");
    std::fs::write(dir.join("dropped.psdd"), design_text()).expect("write dropped.psdd");
    let db = open_temp_db(temp_db_path_for_test("design_dropped"));
    let id = import_path(&db, &dir, false, |_| {}).report.imported_ids()[0];
    let from = own_writes::loaded(&db.lock().expect("lock"), id);

    std::fs::remove_file(dir.join("dropped.psdd")).expect("remove dropped.psdd");
    let second = import_path(&db, &dir, false, |_| {});
    assert!(second.report.imported_ids().is_empty(), "{}", second.report.summary());
    assert_eq!(second.report.unchanged_ids(), vec![id], "{}", second.report.summary());
    assert_eq!(
        rows_of(&db, &[id]),
        vec![(
            "local://dropped.asc".to_string(),
            vec!["dropped.asc".to_string(), "dropped.psdd".to_string()]
        )]
    );
    assert_eq!(own_writes::loaded(&db.lock().expect("lock"), id), from);
}

/// From Save to the start-up check and the import: a design the editor saved is filed under
/// its schedule name, and its `.psdd` is met again without a second row.
#[test]
fn a_saved_design_met_again_by_the_scan_is_not_new() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let asc = pleochroma_cut_core::catalogue_asc(&design, None, None).expect("writes");
    let text_of = |title: &str| {
        let metadata = DesignMetadata {
            id: "0b5f0a8e-5a43-4d52-9c1f-7c8f3a1e2d90".to_owned(),
            title: title.to_owned(),
            ..DesignMetadata::default()
        };
        let extras = DesignExtras {
            metadata: Some(&metadata),
            ..DesignExtras::default()
        };
        design_to_string(&design, None, &extras).expect("serializes")
    };
    let text = text_of("Ring");

    let db = open_temp_db(temp_db_path_for_test("saved_again"));
    let mut parsed = local::import_asc(
        "ring.asc",
        &asc.asc_text,
        Some(("ring.psdd", text.as_bytes())),
    )
    .expect("parses");
    let (file, blobs) =
        pleochroma_formats::native::design::parse_verified(&text).expect("reads");
    local::apply_verified_design_file_meta(&mut parsed, "ring.psdd", &file, &blobs);
    let id = db
        .lock()
        .expect("lock")
        .save_design_with_extras(
            &parsed.entry,
            &parsed.detail,
            &parsed.extras,
            local::supplied_fields(&parsed.entry, &parsed.detail),
            local::LOCAL_SOURCE_ID,
        )
        .expect("saves");

    let dir = temp_dir_for_test("saved_again");
    std::fs::write(dir.join("ring.psdd"), &text).expect("write ring.psdd");
    assert_eq!(count_pending_collisions(&db, &dir, false), (1, 1));
    let found = import_path(&db, &dir, false, |_| {});
    assert_eq!(found.report.imported_ids(), [] as [i64; 0], "{}", found.report.summary());
    assert_eq!(found.report.unchanged_ids(), vec![id], "{}", found.report.summary());
    let both = vec![(
        "local://ring.asc".to_string(),
        vec!["ring.asc".to_string(), "ring.psdd".to_string()],
    )];
    assert_eq!(rows_of(&db, &[id]), both);
    let count = || db.lock().expect("lock").get_total_count().expect("counts");
    assert_eq!(count(), 1);

    std::fs::write(dir.join("ring.psdd"), text_of("Ring, cut again")).expect("write again");
    let newer = import_path(&db, &dir, false, |_| {});
    assert_eq!(newer.report.imported_ids(), vec![id], "{}", newer.report.summary());
    assert_eq!(count(), 1);
    let alone = vec![(
        "local://ring.asc".to_string(),
        vec!["ring.psdd".to_string()],
    )];
    assert_eq!(rows_of(&db, &[id]), alone);
    let read = || {
        db.lock()
            .expect("lock")
            .get_diagram_full(id)
            .expect("reads")
            .expect("exists")
    };
    let stored = read();
    assert_eq!(stored.title, "Ring, cut again");
    let tiers = stored.angle_settings.len();

    rusqlite::Connection::open(db.path())
        .expect("opens")
        .execute_batch("DELETE FROM angle_settings WHERE order_idx = 1")
        .expect("damages the table");
    let repaired = import_path(&db, &dir, false, |_| {});
    assert_eq!(repaired.report.imported_ids(), vec![id], "{}", repaired.report.summary());
    assert_eq!(read().angle_settings.len(), tiers);
    assert_eq!(rows_of(&db, &[id]), alone);

}

/// A design file that keeps its name beside a schedule of the same stem is not called renamed.
#[test]
fn a_design_that_keeps_its_name_beside_another_kind_is_not_called_renamed() {
    let seed = temp_dir_for_test("kind_seed");
    std::fs::write(seed.join("ring.asc"), VALID_ASC).expect("write ring.asc");
    let dir = temp_dir_for_test("kind_design");
    std::fs::write(dir.join("ring.psdd"), design_text()).expect("write ring.psdd");
    let db = open_temp_db(temp_db_path_for_test("kind_design"));
    import_path(&db, &seed, false, |_| {});

    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(
        rows_of(&db, outcome.report.imported_ids()),
        vec![(
            "local://ring.psdd".to_string(),
            vec!["ring.psdd".to_string()]
        )]
    );
    assert!(!outcome.report.summary().contains(" as "), "{}", outcome.report.summary());
    assert!(
        !outcome.report.summary().contains("numbered name"),
        "{}",
        outcome.report.summary()
    );
    assert!(!outcome.report.had_collision());

}

/// A `.psdd` with nothing beside it is a design of its own.
///
/// The folder scan finds it, and it becomes a row holding the file and the angle table read
/// from its tiers.
#[test]
fn a_standalone_design_file_is_imported_as_a_design_of_its_own() {
    let dir = temp_dir_for_test("design_solo");
    std::fs::write(dir.join("solo.psdd"), design_text()).expect("write solo.psdd");

    let db = open_temp_db(temp_db_path_for_test("design_solo"));
    let outcome = import_path(&db, &dir, false, |_| {});
    assert!(
        outcome.report.summary().contains("Imported 1"),
        "summary was: {}",
        outcome.report.summary()
    );
    assert!(!outcome.report.has_failures(), "summary was: {}", outcome.report.summary());

    let rows = rows_of(&db, outcome.report.imported_ids());
    assert_eq!(
        rows,
        vec![(
            "local://solo.psdd".to_string(),
            vec!["solo.psdd".to_string()]
        )]
    );
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn
        .get_diagram_full(outcome.report.imported_ids()[0])
        .expect("query must succeed")
        .expect("row must exist");
    assert_eq!(
        full.angle_settings.len(),
        ConstraintTier::standard_round_brilliant().len(),
        "the angle table comes from the file's own tiers"
    );
    drop(conn);

}

/// A `.psdd` beside a same-stem `.asc` is attached to it: one row, two attachments, and
/// the design file is not also imported on its own.
#[test]
fn a_design_file_beside_an_asc_is_attached_to_it() {
    let dir = temp_dir_for_test("design_paired");
    std::fs::write(dir.join("paired.asc"), VALID_ASC).expect("write paired.asc");
    std::fs::write(dir.join("paired.psdd"), design_text()).expect("write paired.psdd");

    let candidates = collect_import_candidates(&dir, false).expect("candidates");
    assert_eq!(file_names(&candidates), ["paired.asc"]);

    let db = open_temp_db(temp_db_path_for_test("design_paired"));
    let outcome = import_path(&db, &dir, false, |_| {});
    assert!(
        outcome.report.summary().contains("Imported 1"),
        "summary was: {}",
        outcome.report.summary()
    );
    let rows = rows_of(&db, outcome.report.imported_ids());
    assert_eq!(
        rows,
        vec![(
            "local://paired.asc".to_string(),
            vec!["paired.asc".to_string(), "paired.psdd".to_string()]
        )]
    );

}

/// The `.psdd` file beside an `.asc` is found only when it is a design file: one that is
/// not is ignored.
#[test]
fn the_design_file_beside_an_asc_is_found_only_if_it_is_a_design() {
    let dir = temp_dir_for_test("design_preferred");
    let asc = dir.join("both.asc");
    std::fs::write(&asc, VALID_ASC).expect("write both.asc");
    std::fs::write(dir.join("both.psdd"), design_text()).expect("write design");
    let stop = std::sync::atomic::AtomicBool::new(false);
    let scan = scan_import(&asc, false, &stop).expect("scan");
    assert_eq!(scan.files[0].design_file, Some(dir.join("both.psdd")));

    std::fs::write(dir.join("both.psdd"), "not a design file").expect("overwrite");
    let db = open_temp_db(temp_db_path_for_test("design_preferred"));
    let plan = plan_import(&db, &asc, false, &stop).expect("plan");
    assert!(
        plan.files[0].companion.is_none(),
        "a .psdd file that is not a design file is ignored"
    );

}

/// Extension handling in the scan.
///
/// `.psdd` is recognised in any case, next to the other design kinds. Picking a file directly
/// accepts a stand-alone design file, and redirects to the `.asc` beside an attached one.
#[test]
fn the_scan_recognises_design_files() {
    let dir = temp_dir_for_test("design_scan");
    std::fs::write(dir.join("alone.PSDD"), design_text()).expect("write alone");
    std::fs::write(dir.join("with_asc.asc"), VALID_ASC).expect("write with_asc.asc");
    std::fs::write(dir.join("with_asc.psdd"), design_text()).expect("write with_asc design");
    std::fs::write(dir.join("notes.txt"), "x").expect("write notes");

    let folder = collect_import_candidates(&dir, false).expect("folder candidates");
    assert_eq!(file_names(&folder), ["alone.PSDD", "with_asc.asc"]);

    let alone = collect_import_candidates(&dir.join("alone.PSDD"), false).expect("alone");
    assert_eq!(file_names(&alone), ["alone.PSDD"]);

    let attached = collect_import_candidates(&dir.join("with_asc.psdd"), false).expect("attached");
    assert_eq!(file_names(&attached), ["with_asc.asc"]);

    let empty = temp_dir_for_test("design_scan_empty");
    std::fs::write(empty.join("readme.txt"), "x").expect("write readme");
    let none = collect_import_candidates(&empty, false);
    assert!(none.is_err_and(|message| message.contains(".psdd")));

}
