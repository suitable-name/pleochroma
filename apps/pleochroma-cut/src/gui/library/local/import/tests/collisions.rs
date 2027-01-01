//! Filename collisions on import: the merge-and-invalidate behaviour of a re-import, the
//! pre-import collision scan and the confirm decision built on its count.

use super::{
    super::{
        confirm::count_pending_collisions,
        pipeline::{RunOutcome, import_path, import_plan, import_plan_observed},
        plan::plan_import,
        report::PickReport,
    },
    write_stamped,
};
use crate::gui::library::{
    local::helpers::test_support::{
        TestFolder, VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
    },
    own_writes,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, design_to_string},
};
use pleochroma_cut_test_support::markdown::Page;
use pleochroma_formats::native::design::DesignMetadata;
use pleochroma_vault::db::sqlite::Database;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime},
};

/// Does what a cutter and a preview batch do to row `id`: types a designer name in the
/// metadata editor and stores a preview picture of the current geometry.
fn type_a_designer_and_store_a_preview(db: &std::sync::Mutex<Database>, id: i64) {
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn
        .get_diagram_full(id)
        .expect("query must succeed")
        .expect("row must exist");
    let update = pleochroma_vault::model::metadata_update::MetadataUpdate {
        designer_info: Some("Test Designer".to_string()),
        shape: full.shape,
        refractive_index: full.refractive_index,
        index_gear: full.index_gear,
        facets_count: full.facets_count,
        symmetry_order: full.symmetry_order,
        mirror_symmetry: full.mirror_symmetry,
        lw_ratio: full.lw_ratio,
        hw_ratio: full.hw_ratio,
        cw_ratio: full.cw_ratio,
        pw_ratio: full.pw_ratio,
        volume: full.volume,
    };
    conn.update_diagram_metadata(id, &update)
        .expect("metadata update must succeed");
    conn.save_preview_images(
        id,
        Some(b"stale-front-png"),
        None,
        111_111,
        "test-fingerprint",
        conn.entry_updated_at(id).unwrap(),
    )
    .expect("preview save must succeed");
}

/// A file the library holds is not written; an edited copy replaces the design, drops the
/// preview of the old geometry and keeps the typed fields.
#[test]
fn importing_an_unchanged_file_changes_nothing_and_a_changed_one_drops_the_preview() {
    let dir = temp_dir_for_test("reimport_merge");
    std::fs::write(dir.join("reimport.asc"), VALID_ASC).expect("write reimport.asc");

    let db = open_temp_db(temp_db_path_for_test("reimport_merge"));

    let first = import_path(&db, &dir, false, |_| {});
    assert_eq!(
        first.report.imported_ids().len(),
        1,
        "first import must create one row"
    );
    let id = first.report.imported_ids()[0];

    type_a_designer_and_store_a_preview(&db, id);

    let revision = |db: &std::sync::Arc<std::sync::Mutex<Database>>| {
        db.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry_updated_at(id)
            .expect("revision")
    };
    let before = revision(&db);
    let unchanged = import_path(&db, &dir, false, |_| {});
    assert!(unchanged.report.imported_ids().is_empty(), "{}", unchanged.report.summary());
    assert_eq!(unchanged.report.unchanged_ids(), vec![id]);
    assert!(!unchanged.report.has_failures());
    assert_eq!(revision(&db), before, "nothing was written");
    assert_eq!(
        db.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_preview_images(id)
            .expect("preview query must succeed")
            .front,
        Some(b"stale-front-png".to_vec())
    );

    std::fs::write(
        dir.join("reimport.asc"),
        VALID_ASC.replace("I 1.72", "I 1.74"),
    )
    .expect("edit reimport.asc");
    let second = import_path(&db, &dir, false, |_| {});
    assert!(
        second
            .report.summary()
            .contains("1 design was updated (reimport.asc)"),
        "summary must report the collision: {}",
        second.report.summary()
    );
    assert_eq!(
        second.report.imported_ids(),
        vec![id],
        "a changed file of the design must update the SAME row, not create a new one"
    );
    assert_eq!(second.report.unchanged_ids(), [] as [i64; 0]);

    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn
        .get_diagram_full(id)
        .expect("query must succeed")
        .expect("row must exist");
    assert_eq!(
        full.designer_info.as_deref(),
        Some("Test Designer"),
        "hand-typed designer_info must survive a re-import collision"
    );

    let preview = conn
        .get_preview_images(id)
        .expect("preview query must succeed");
    assert!(
        preview.front.is_none() && preview.generated_at.is_none(),
        "the stale preview must be invalidated by a re-import collision"
    );
    drop(conn);

}

/// Two different designs with one file name and one title (they differ in the cut only)
/// are two rows, and importing the second folder again settles against its own numbered row.
#[test]
fn two_same_named_designs_with_one_title_stay_two_rows_over_a_second_import() {
    let first_dir = temp_dir_for_test("same_name_first");
    let second_dir = temp_dir_for_test("same_name_second");
    std::fs::write(first_dir.join("round.asc"), VALID_ASC).expect("write first round.asc");
    std::fs::write(
        second_dir.join("round.asc"),
        VALID_ASC.replace("84 76 68 60", "84 76 68 12"),
    )
    .expect("write second round.asc");
    let db = open_temp_db(temp_db_path_for_test("same_name"));

    let first = import_path(&db, &first_dir, false, |_| {});
    let second = import_path(&db, &second_dir, false, |_| {});
    assert_eq!(first.report.imported_ids().len(), 1);
    assert_eq!(second.report.imported_ids().len(), 1);
    assert_ne!(
        first.report.imported_ids(), second.report.imported_ids(),
        "the second design must not replace the first"
    );
    let again = import_path(&db, &second_dir, false, |_| {});
    assert_eq!(
        again.report.unchanged_ids(), second.report.imported_ids(),
        "the second design finds its own numbered row"
    );
    assert!(again.report.imported_ids().is_empty(), "{}", again.report.summary());
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let numbered = conn
        .get_diagram_full(second.report.imported_ids()[0])
        .expect("query must succeed")
        .expect("row must exist");
    assert_eq!(numbered.url, "local://round (2).asc");
    assert!(
        conn.local_entry_id_for_file_name("round (3).asc")
            .expect("lookup")
            .is_none(),
        "no third row"
    );
    drop(conn);
    let export = Page::open("docs/export.md");
    assert!(export.flat().contains("the first free numbered name"));

}

/// Same files, another angle table read from them: the row is written again and keeps its
/// pictures, also a row with a numbered name.
#[test]
fn an_incomplete_angle_table_is_written_again_and_keeps_the_pictures() {
    let first_dir = temp_dir_for_test("table_first");
    let second_dir = temp_dir_for_test("table_second");
    std::fs::write(first_dir.join("a.asc"), VALID_ASC).expect("write first a.asc");
    std::fs::write(
        second_dir.join("a.asc"),
        VALID_ASC.replace("84 76 68 60", "84 76 68 12"),
    )
    .expect("write second a.asc");
    let db = open_temp_db(temp_db_path_for_test("table_again"));
    let rows = [&first_dir, &second_dir].map(|dir| {
        let outcome = import_path(&db, dir, false, |_| {});
        assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
        outcome.report.imported_ids()[0]
    });
    let urls = {
        let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        rows.map(|id| {
            let revision = conn.entry_updated_at(id).expect("revision");
            conn.save_preview_images(id, Some(&[1]), None, 5, "fp", revision)
                .expect("picture");
            conn.get_diagram_full(id).expect("reads").expect("exists").url
        })
    };
    assert_eq!(urls[1], "local://a (2).asc");
    rusqlite::Connection::open(db.path())
        .expect("opens")
        .execute_batch("DELETE FROM angle_settings WHERE order_idx = 1")
        .expect("damages both tables");

    for (dir, (id, url)) in [&first_dir, &second_dir]
        .into_iter()
        .zip(rows.into_iter().zip(urls))
    {
        let from = own_writes::loaded(&db.lock().expect("lock"), id);
        let outcome = import_path(&db, dir, false, |_| {});
        assert_eq!(outcome.report.imported_ids(), vec![id], "{}", outcome.report.summary());
        assert_eq!(outcome.report.unchanged_ids(), [] as [i64; 0]);
        let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let full = conn.get_diagram_full(id).expect("reads").expect("exists");
        assert_eq!(full.angle_settings.len(), 2);
        assert_eq!(full.url, url);
        assert_eq!(
            conn.get_preview_images(id).expect("picture").generated_at,
            Some(5)
        );
        assert!(own_writes::takes_a_result(&conn, &from));
    }

}

// --- files of one name in one pick ---

/// A folder of the test with `files` (relative path, text, seconds after 1,700,000,000).
fn stamped_folder(label: &str, files: &[(&str, &str, u64)]) -> TestFolder {
    let dir = temp_dir_for_test(label);
    for &(name, text, seconds) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("create folder");
        let stamp = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds);
        write_stamped(&path, text, stamp);
    }
    dir
}

/// The cut of [`VALID_ASC`] for another material: other angles, the same structure.
fn topaz() -> String {
    VALID_ASC
        .replace("-41.000000", "-42.000000")
        .replace("a 41.000000", "a 39.000000")
}

/// The url and the bytes of the first attachment of row `id`.
fn url_and_bytes(db: &std::sync::Mutex<Database>, id: i64) -> (String, Vec<u8>) {
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn.get_diagram_full(id).expect("reads").expect("exists");
    drop(conn);
    let bytes = full.attached_files[0].content.clone();
    (full.url, bytes)
}

fn revision_and_bytes(db: &std::sync::Mutex<Database>, id: i64) -> (Option<i64>, Vec<u8>) {
    let revision = db
        .lock()
        .expect("lock")
        .entry_updated_at(id)
        .expect("revision");
    (revision, url_and_bytes(db, id).1)
}

#[test]
fn two_files_of_one_name_and_title_in_one_pick_are_two_designs() {
    let topaz = topaz();
    let dir = stamped_folder(
        "one_name",
        &[
            ("quartz/Brilliant.asc", VALID_ASC, 0),
            ("topaz/Brilliant.asc", &topaz, 100),
        ],
    );
    let db = open_temp_db(temp_db_path_for_test("one_name"));
    let plan = plan_import(&db, &dir, true, &AtomicBool::new(false)).expect("plan");
    assert_eq!(plan.repeated(), ["Brilliant.asc"]);
    assert_eq!(plan.collisions(), 0);

    let outcome = import_plan(&db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 2, "{}", outcome.report.summary());
    assert_eq!(
        url_and_bytes(&db, outcome.report.imported_ids()[0]),
        (
            "local://Brilliant.asc".to_owned(),
            VALID_ASC.as_bytes().to_vec()
        )
    );
    assert_eq!(
        url_and_bytes(&db, outcome.report.imported_ids()[1]),
        (
            "local://Brilliant (2).asc".to_owned(),
            topaz.as_bytes().to_vec()
        )
    );

}

#[test]
fn a_file_that_matched_a_row_is_not_replaced_by_the_next_file_of_the_pick() {
    let topaz = topaz();
    let dir = stamped_folder(
        "matched",
        &[
            ("quartz/Brilliant.asc", VALID_ASC, 0),
            ("topaz/Brilliant.asc", &topaz, 100),
        ],
    );
    let db = open_temp_db(temp_db_path_for_test("matched"));
    let first = import_path(&db, &dir.join("quartz"), false, |_| {}).report.imported_ids()[0];
    let before = revision_and_bytes(&db, first);

    let outcome = import_path(&db, &dir, true, |_| {});
    assert_eq!(outcome.report.unchanged_ids(), vec![first], "{}", outcome.report.summary());
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    assert_eq!(
        url_and_bytes(&db, outcome.report.imported_ids()[0]).0,
        "local://Brilliant (2).asc"
    );
    assert_eq!(revision_and_bytes(&db, first), before);

}

#[test]
fn of_two_versions_of_one_design_file_the_newer_is_kept() {
    let version = |half_width: f64| {
        let design = Design::new(
            PreformSpec::block(half_width, 1.0, half_width),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let metadata = DesignMetadata {
            id: "0b5f0a8e-5a43-4d52-9c1f-7c8f3a1e2d90".to_owned(),
            title: "Ring".to_owned(),
            ..DesignMetadata::default()
        };
        let extras = DesignExtras {
            metadata: Some(&metadata),
            ..DesignExtras::default()
        };
        design_to_string(&design, None, &extras).expect("serializes")
    };
    let (old_folder, new_folder) = (version(2.0), version(2.5));
    for (label, old_at, new_at, kept) in [
        ("versions_in_order", 0, 100, &new_folder),
        ("versions_swapped", 100, 0, &old_folder),
    ] {
        let dir = stamped_folder(
            label,
            &[
                ("a_old/ring.psdd", &old_folder, old_at),
                ("b_new/ring.psdd", &new_folder, new_at),
            ],
        );
        let db = open_temp_db(temp_db_path_for_test(label));
        let outcome = import_path(&db, &dir, true, |_| {});
        assert_eq!(db.lock().expect("lock").get_total_count().expect("counts"), 1);
        assert_eq!(
            url_and_bytes(&db, outcome.report.imported_ids()[0]).1,
            kept.as_bytes(),
            "{label}"
        );
        assert!(
            outcome
                .report.summary()
                .contains("ring.psdd: two versions of one design; the newer file was kept"),
            "{}",
            outcome.report.summary()
        );
        assert!(outcome.report.had_notes(), "{label}");
        assert!(!outcome.report.had_collision(), "{label}");
    }
}

#[test]
fn a_design_the_library_holds_is_met_before_its_namesakes() {
    let topaz = topaz();
    let seed = stamped_folder("held_seed", &[("Brilliant.asc", VALID_ASC, 0)]);
    let db = open_temp_db(temp_db_path_for_test("held"));
    let first = import_path(&db, &seed, false, |_| {}).report.imported_ids()[0];
    let before = revision_and_bytes(&db, first);
    let dir = stamped_folder(
        "held",
        &[
            ("a_topaz/Brilliant.asc", &topaz, 0),
            ("b_quartz/Brilliant.asc", VALID_ASC, 100),
        ],
    );

    let plan = plan_import(&db, &dir, true, &AtomicBool::new(false)).expect("plan");
    assert!(plan.files[0].path.ends_with("b_quartz/Brilliant.asc"));
    let outcome = import_plan(&db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert_eq!(outcome.report.unchanged_ids(), vec![first], "{}", outcome.report.summary());
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    assert_eq!(
        url_and_bytes(&db, outcome.report.imported_ids()[0]),
        (
            "local://Brilliant (2).asc".to_owned(),
            topaz.as_bytes().to_vec()
        )
    );
    assert_eq!(revision_and_bytes(&db, first), before);

}

// --- count_pending_collisions ---

#[test]
fn count_pending_collisions_finds_no_collisions_in_an_empty_catalogue() {
    let dir = temp_dir_for_test("collisions_none");
    std::fs::write(dir.join("fresh.asc"), VALID_ASC).expect("write fresh.asc");
    let db = open_temp_db(temp_db_path_for_test("collisions_none"));

    assert_eq!(count_pending_collisions(&db, &dir, false), (0, 1));

}

#[test]
fn count_pending_collisions_flags_a_filename_already_in_the_catalogue() {
    let dir = temp_dir_for_test("collisions_some");
    std::fs::write(dir.join("existing.asc"), VALID_ASC).expect("write existing.asc");
    std::fs::write(dir.join("new.asc"), VALID_ASC).expect("write new.asc");
    let db = open_temp_db(temp_db_path_for_test("collisions_some"));

    // Seed the catalogue with a row named `existing.asc` through a real import from a
    // different folder: collisions match by the name family of the file name (`family_of`).
    let seed_dir = temp_dir_for_test("collisions_some_seed");
    std::fs::write(seed_dir.join("existing.asc"), VALID_ASC).expect("write seed existing.asc");
    let seeded = import_path(&db, &seed_dir, false, |_| {});
    assert_eq!(seeded.report.imported_ids().len(), 1, "seed import must succeed");

    // Nothing was written by the scan itself: re-running it gives the identical
    // answer, and the seeded row above is still the only row in the catalogue.
    assert_eq!(count_pending_collisions(&db, &dir, false), (1, 2));
    assert_eq!(count_pending_collisions(&db, &dir, false), (1, 2));

}

#[test]
fn count_pending_collisions_is_zero_zero_for_an_unreadable_path() {
    let db = open_temp_db(temp_db_path_for_test("collisions_unreadable"));
    let missing = std::env::temp_dir().join("pleochroma_cut_test_does_not_exist_at_all");

    assert_eq!(count_pending_collisions(&db, &missing, false), (0, 0));

}

// --- A cancelled import ---

/// The five files of the cancelled imports.
const FIVE: [&str; 5] = ["a.asc", "b.asc", "c.asc", "d.asc", "e.asc"];

/// Imports [`FIVE`] and raises the flag when `raise_at` has been read; `None` raises it before
/// the first file. With `tagged`, the library holds `b.asc` and its row is tagged after the
/// plan.
fn cancelled_import(label: &str, raise_at: Option<&str>, tagged: bool) -> (RunOutcome, usize) {
    let dir = temp_dir_for_test(label);
    for name in FIVE {
        std::fs::write(dir.join(name), VALID_ASC).expect("write");
    }
    let db = open_temp_db(temp_db_path_for_test(label));
    let seed = temp_dir_for_test(&format!("{label}_seed"));
    if tagged {
        std::fs::write(seed.join("b.asc"), VALID_ASC.replace("I 1.72", "I 1.74"))
            .expect("write seed");
        import_path(&db, &seed, false, |_| {});
    }
    let stop = AtomicBool::new(false);
    let plan = plan_import(&db, &dir, false, &stop).expect("plan");
    if tagged {
        let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = conn
            .local_entry_id_for_file_name("b.asc")
            .expect("lookup")
            .expect("the row exists");
        conn.add_tag_to_entry(id, "Competition").expect("tag");
    }
    stop.store(raise_at.is_none(), Ordering::SeqCst);
    let outcome = import_plan_observed(
        &db,
        plan,
        PickReport::default(),
        &stop,
        |_| {},
        |path| {
            if raise_at.is_some_and(|name| path.ends_with(name)) {
                stop.store(true, Ordering::SeqCst);
            }
        },
    );
    let rows = FIVE
        .iter()
        .filter(|&&name| {
            db.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .local_entry_id_for_file_name(name)
                .expect("lookup")
                .is_some()
        })
        .count();
    (outcome, rows)
}

#[test]
fn a_stopped_import_keeps_what_it_wrote_and_counts_the_rest() {
    let (first, rows) = cancelled_import("cancel_b", Some("b.asc"), false);
    assert_eq!(rows, 2);
    assert_eq!(first.report.not_reached, 3);
    assert!(!first.report.has_failures());
    let said = first.report.summary();
    assert!(
        said.ends_with(" Cancelled: 3 files were not imported."),
        "{said}"
    );

    let (second, _) = cancelled_import("cancel_conflict", Some("c.asc"), true);
    assert!(second.conflicts.is_none());
    assert_eq!(second.report.not_reached, 3);

    let (third, rows) = cancelled_import("cancel_last", Some("e.asc"), false);
    assert_eq!(rows, 5);
    assert_eq!(third.report.not_reached, 0);
    assert!(!third.report.summary().contains("Cancelled"));

    let (fourth, rows) = cancelled_import("cancel_before", None, false);
    assert_eq!(rows, 0);
    assert_eq!(fourth.report.not_reached, 5);
    let said = fourth.report.summary();
    assert!(said.starts_with("No design was imported."), "{said}");
}
