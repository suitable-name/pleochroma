//! The pairing of schedules and design files, how often a folder is listed and a file is opened,
//! and the refusal of a pick in which nothing was found.

use super::{
    super::super::{
        confirm::count_pending_collisions,
        file_read::OPENED,
        listing::{READS, ScannedFile},
        pipeline::{import_path, import_plan},
        plan::plan_import,
        report::PickReport,
        scan::{MAX_RECURSE_DEPTH, scan_import},
    },
    design_text,
};
use crate::gui::library::local::helpers::test_support::{
    VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
};
use pleochroma_vault::db::sqlite::Database;
use std::{
    cell::Cell,
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, PoisonError, atomic::AtomicBool},
};

/// The names of the files attached to the design `id`.
fn attached(db: &Arc<Mutex<Database>>, id: i64) -> Vec<String> {
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    guard
        .get_diagram_with_design_files(id)
        .expect("reads")
        .expect("a row")
        .attached_files
        .iter()
        .map(|file| file.name.clone())
        .collect()
}

/// How many of `ids` have a design file attached.
fn with_design_file(db: &Arc<Mutex<Database>>, ids: &[i64]) -> usize {
    ids.iter()
        .filter(|&&id| {
            attached(db, id)
                .iter()
                .any(|name| Path::new(name).extension().is_some_and(|e| e == "psdd"))
        })
        .count()
}

#[test]
fn a_folder_is_listed_once_for_the_scan_and_once_for_the_import() {
    let one = temp_dir_for_test("listing_counts");
    let two = one.join("two");
    std::fs::create_dir(&two).expect("folder");
    let write = |folder: &Path, stem: &str| {
        let text = VALID_ASC.replace("Trichecker-12", stem);
        std::fs::write(folder.join(format!("{stem}.asc")), text).expect("write");
    };
    for number in 0..50 {
        let stem = format!("f{number:02}");
        write(&one, &stem);
        if number < 10 {
            std::fs::write(one.join(format!("{stem}.psdd")), design_text()).expect("write");
        }
    }
    for number in 0..3 {
        write(&two, &format!("g{number}"));
    }
    let db = open_temp_db(temp_db_path_for_test("listing_counts"));
    let listed = |folder: &Path| READS.with_borrow(|reads| reads.get(folder).copied());
    READS.with_borrow_mut(HashMap::clear);
    let never = AtomicBool::new(false);

    let plan = plan_import(&db, &one, true, &never).expect("plan");
    assert_eq!((listed(&one), listed(&two)), (Some(1), Some(1)));

    let outcome = import_plan(&db, plan, PickReport::default(), &never, |_| {});
    assert_eq!((listed(&one), listed(&two)), (Some(2), Some(2)));
    let ids = outcome.report.imported_ids();
    assert_eq!(ids.len(), 53, "{}", outcome.report.summary());
    assert_eq!(with_design_file(&db, ids), 10);
}

#[test]
fn the_start_up_check_reads_no_file() {
    let dir = temp_dir_for_test("check_opens_nothing");
    std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write");
    std::fs::write(dir.join("a.psdd"), design_text()).expect("write");
    std::fs::write(dir.join("b.asc"), VALID_ASC).expect("write");
    std::fs::write(dir.join("b.psdd"), "no design").expect("write");
    let db = open_temp_db(temp_db_path_for_test("check_opens_nothing"));
    OPENED.set(0);

    assert_eq!(count_pending_collisions(&db, &dir, false), (0, 2));
    assert_eq!(OPENED.with(Cell::get), 0);

    plan_import(&db, &dir, false, &AtomicBool::new(false)).expect("plan");
    assert_eq!(OPENED.with(Cell::get), 4);
}

#[test]
fn a_single_pick_brings_its_partner() {
    let dir = temp_dir_for_test("single_pick");
    for name in ["Gem.Asc", "Cut.gem", "Cut.ASC"] {
        std::fs::write(dir.join(name), VALID_ASC).expect("write");
    }
    for name in ["Gem.PSDD", "Solo.Psdd", "Cut.psdd"] {
        std::fs::write(dir.join(name), design_text()).expect("write");
    }
    let never = AtomicBool::new(false);
    let pair = |file: &str, design: Option<&str>| ScannedFile {
        path: dir.join(file),
        design_file: design.map(|name| dir.join(name)),
    };
    for (picked, expected) in [
        ("Gem.PSDD", pair("Gem.Asc", Some("Gem.PSDD"))),
        ("Gem.Asc", pair("Gem.Asc", Some("Gem.PSDD"))),
        ("Solo.Psdd", pair("Solo.Psdd", None)),
        ("Cut.psdd", pair("Cut.ASC", Some("Cut.psdd"))),
        // The cutter chose the file, so the schedule of a better kind does not replace it.
        ("Cut.gem", pair("Cut.gem", Some("Cut.psdd"))),
    ] {
        let scan = scan_import(&dir.join(picked), false, &never).expect("scan");
        assert_eq!(scan.files, [expected], "{picked}");
    }

    let missing = dir.join("missing.asc");
    assert_eq!(
        scan_import(&missing, false, &never),
        Err(format!("'{}' is not a file or folder.", missing.display()))
    );
    let empty = temp_dir_for_test("single_pick_empty");
    let refused = scan_import(&empty, false, &never).expect_err("nothing");
    assert!(refused.starts_with("No "), "{refused}");
}

/// Writes a design file whose first bytes are sound and whose last line is no text.
fn write_broken_behind_head(path: &Path) {
    let text = design_text();
    let last = text.trim_end().rfind('\n').map_or(0, |end| end + 1);
    let mut bytes = text.as_bytes()[..last].to_vec();
    for _ in 0..1200 {
        bytes.extend_from_slice(
            b"# a comment line that fills the head of the file and more beyond\n",
        );
    }
    bytes.extend_from_slice(&text.as_bytes()[last..]);
    bytes.extend_from_slice(b"# \xFF\n");
    std::fs::write(path, bytes).expect("write");
}

#[test]
fn a_broken_design_file_is_named_once_when_its_schedule_is_asked_about_again() {
    let dir = temp_dir_for_test("broken_asked_again");
    std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write");
    write_broken_behind_head(&dir.join("a.psdd"));
    let other = temp_dir_for_test("broken_asked_again_other");
    std::fs::write(other.join("a.asc"), VALID_ASC).expect("write");
    let db = open_temp_db(temp_db_path_for_test("broken_asked_again"));
    let never = AtomicBool::new(false);

    let plan = plan_import(&db, &dir, false, &never).expect("plan");
    import_path(&db, &other, false, |_| {});
    let first = import_plan(&db, plan, PickReport::default(), &never, |_| {});
    let conflicts = first.conflicts.expect("asked again");
    let second = import_plan(&db, conflicts.plan, first.report, &never, |_| {});

    let summary = second.report.summary();
    assert_eq!(summary.matches("a.psdd beside a.asc").count(), 1, "{summary}");
}

#[test]
fn a_design_file_with_broken_text_behind_a_good_header_is_not_attached() {
    let dir = temp_dir_for_test("broken_behind_head");
    std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write");
    write_broken_behind_head(&dir.join("a.psdd"));
    let db = open_temp_db(temp_db_path_for_test("broken_behind_head"));
    let never = AtomicBool::new(false);

    let plan = plan_import(&db, &dir, false, &never).expect("plan");
    assert!(plan.files[0].companion.is_some());
    let outcome = import_plan(&db, plan, PickReport::default(), &never, |_| {});

    let ids = outcome.report.imported_ids();
    assert_eq!(ids.len(), 1, "{}", outcome.report.summary());
    assert_eq!(attached(&db, ids[0]), ["a.asc"]);
    assert!(outcome.report.has_failures());
    let summary = outcome.report.summary();
    assert!(summary.contains("a.psdd beside a.asc"), "{summary}");
}

#[test]
fn stems_in_another_letter_case_or_accent_form_are_one_design() {
    let dir = temp_dir_for_test("stem_forms");
    for name in ["Ring.asc", "Caf\u{e9}.asc", "other.asc"] {
        std::fs::write(dir.join(name), VALID_ASC).expect("write");
    }
    for name in ["ring.psdd", "Cafe\u{301}.psdd"] {
        std::fs::write(dir.join(name), design_text()).expect("write");
    }
    let never = AtomicBool::new(false);

    let scan = scan_import(&dir, false, &never).expect("scan");
    let pair = |file: &str, design: Option<&str>| ScannedFile {
        path: dir.join(file),
        design_file: design.map(|name| dir.join(name)),
    };
    assert_eq!(
        scan.files,
        [
            pair("Caf\u{e9}.asc", Some("Cafe\u{301}.psdd")),
            pair("other.asc", None),
            pair("Ring.asc", Some("ring.psdd")),
        ]
    );

    let db = open_temp_db(temp_db_path_for_test("stem_forms"));
    let outcome = import_path(&db, &dir, false, |_| {});
    let ids = outcome.report.imported_ids();
    assert_eq!(ids.len(), 3, "{}", outcome.report.summary());
    assert_eq!(with_design_file(&db, ids), 2);
}

#[test]
fn an_unread_folder_is_named_when_nothing_was_found() {
    let root = temp_dir_for_test("nothing_but_too_deep");
    let mut deepest = root.to_path_buf();
    for _ in 0..MAX_RECURSE_DEPTH + 2 {
        deepest.push("d");
    }
    std::fs::create_dir_all(&deepest).expect("create the deep tree");
    std::fs::write(deepest.join("deep.asc"), VALID_ASC).expect("write");

    let refused = scan_import(&root, true, &AtomicBool::new(false)).expect_err("nothing");

    let start = format!(
        "No .psdd, .asc, .gem or .gcs files were found in '{}'. The folder could not be read \
         completely: 1 place is missing (",
        root.display()
    );
    assert!(refused.starts_with(&start), "{refused}");
    assert!(refused.ends_with(")."), "{refused}");
    assert!(refused.contains("nested deeper than 32 folders"), "{refused}");
}

#[test]
fn an_empty_folder_with_subfolders_says_they_were_not_searched() {
    let never = AtomicBool::new(false);
    let sentence = |folder: &Path| {
        format!(
            "No .psdd, .asc, .gem or .gcs files were found in '{}'.",
            folder.display()
        )
    };

    let below = temp_dir_for_test("subfolders_hold_a_design");
    std::fs::create_dir(below.join("sub")).expect("folder");
    std::fs::write(below.join("sub").join("a.asc"), VALID_ASC).expect("write");
    let refused = scan_import(&below, false, &never).expect_err("not searched");
    assert_eq!(
        refused,
        format!("{} Its subfolders were not searched.", sentence(&below))
    );
    let found = scan_import(&below, true, &never).expect("searched");
    assert_eq!(found.files.len(), 1);

    let empty = temp_dir_for_test("nothing_at_all");
    assert_eq!(
        scan_import(&empty, false, &never),
        Err(sentence(&empty))
    );

    let notes = temp_dir_for_test("subfolders_hold_notes");
    std::fs::create_dir(notes.join("sub")).expect("folder");
    std::fs::write(notes.join("sub").join("readme.txt"), "x").expect("write");
    assert_eq!(scan_import(&notes, true, &never), Err(sentence(&notes)));

    let only_notes = temp_dir_for_test("only_notes");
    std::fs::write(only_notes.join("readme.txt"), "x").expect("write");
    assert_eq!(
        scan_import(&only_notes, false, &never),
        Err(sentence(&only_notes))
    );
}
