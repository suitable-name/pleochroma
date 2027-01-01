//! The scan and the import plan: sibling pairing by real directory entries, the guarded walk
//! from the picked folder, and an import that runs on exactly the plan the cutter approved.

use super::{
    super::{
        pipeline::{import_path, import_plan},
        plan::{PlanRefusal, plan_files, plan_import},
        report::PickReport,
        scan::{MAX_RECURSE_DEPTH, Walk, scan_import},
    },
    collect_import_candidates, paths_of,
};
use crate::gui::library::local::helpers::test_support::{
    VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, design_to_string},
};
use pleochroma_cut_test_support::markdown::Page;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

mod pairing;

/// The text of a design file for the standard round brilliant.
fn design_text() -> String {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design_to_string(&design, None, &DesignExtras::default()).expect("serializes")
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect()
}

/// A `Gem.PSDD` beside a `Gem.Asc` is paired by the directory's real entries, in any letter
/// case. The folder imports the pair once, picking either sibling names the schedule, and the
/// design file is found with its real name, also on a case-sensitive file system.
#[test]
fn mixed_case_siblings_pair_into_one_import() {
    let dir = temp_dir_for_test("mixed_case_pair");
    std::fs::write(dir.join("Gem.Asc"), VALID_ASC).expect("write Gem.Asc");
    std::fs::write(dir.join("Gem.PSDD"), design_text()).expect("write Gem.PSDD");
    std::fs::write(dir.join("Solo.Psdd"), design_text()).expect("write Solo.Psdd");

    let folder = collect_import_candidates(&dir, false).expect("folder");
    assert_eq!(names(&folder), ["Gem.Asc", "Solo.Psdd"]);
    let picked_design = collect_import_candidates(&dir.join("Gem.PSDD"), false).expect("pick");
    assert_eq!(names(&picked_design), ["Gem.Asc"]);
    let picked_schedule = collect_import_candidates(&dir.join("Gem.Asc"), false).expect("pick");
    assert_eq!(names(&picked_schedule), ["Gem.Asc"]);
    let scan = scan_import(&dir.join("Gem.Asc"), false, &AtomicBool::new(false)).expect("scan");
    assert_eq!(scan.files[0].design_file, Some(dir.join("Gem.PSDD")));

    let db = open_temp_db(temp_db_path_for_test("mixed_case_pair"));
    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 2, "{}", outcome.report.summary());
    let export = Page::open("docs/export.md");
    assert!(export.flat().contains("(any letter case, `Gem.Asc` and `Gem.PSDD`)"));

}

/// With several schedules of one stem, `.asc` wins over `.gem` and
/// `.gcs`, whatever the letter case, and the choice does not depend on directory order.
#[test]
fn the_schedule_kind_priority_is_asc_then_gem_then_gcs() {
    let dir = temp_dir_for_test("schedule_priority");
    std::fs::write(dir.join("Cut.GCS"), "x").expect("write gcs");
    std::fs::write(dir.join("Cut.gem"), "x").expect("write gem");
    std::fs::write(dir.join("Cut.ASC"), VALID_ASC).expect("write asc");
    std::fs::write(dir.join("Cut.psdd"), design_text()).expect("write design");

    let picked = collect_import_candidates(&dir.join("Cut.psdd"), false).expect("pick");
    assert_eq!(names(&picked), ["Cut.ASC"]);
    let export = Page::open("docs/export.md");
    assert!(
        export
            .flat()
            .contains("`.asc` is imported first in preference to `.gem`, then `.gcs`")
    );

}

/// The picked folder is guarded like any folder it walks. A child
/// that links back to it does not list its files a second time.
#[test]
fn a_link_back_to_the_picked_folder_adds_nothing_twice() {
    let root = temp_dir_for_test("scan_root_loop");
    std::fs::write(root.join("real.asc"), VALID_ASC).expect("write real.asc");
    let link = root.join("back_to_root");
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_dir(&root, &link);
    #[cfg(not(windows))]
    let linked = std::os::unix::fs::symlink(&root, &link);
    if let Err(error) = linked {
        pleochroma_cut_test_support::skip::report(
            "a_link_back_to_the_picked_folder_adds_nothing_twice",
            &format!("no symlink ({error})"),
        );
        return;
    }

    let scan = scan_import(&root, true, &AtomicBool::new(false)).expect("scan");
    let found = paths_of(scan.files);
    assert_eq!(names(&found), ["real.asc"], "{found:?}");

}

/// What the walk cannot look at is reported, not swallowed: a folder
/// that cannot be read, and a folder below the depth cap.
#[test]
fn an_unreadable_folder_and_the_depth_cap_are_reported_as_an_incomplete_scan() {
    let root = temp_dir_for_test("scan_incomplete");
    let missing = root.join("not_there");
    let mut visited = HashSet::new();
    let mut out = Vec::new();
    let mut notes = Vec::new();
    let mut problems = Vec::new();
    let stop = AtomicBool::new(false);
    Walk {
        recurse: true,
        max_depth: MAX_RECURSE_DEPTH,
        visited: &mut visited,
        files: &mut out,
        notes: &mut notes,
        problems: &mut problems,
        stop: &stop,
    }
    .enter(&missing, 0);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("could not read folder"),
        "{problems:?}"
    );

    let level1 = root.join("level1");
    std::fs::create_dir_all(level1.join("level2")).expect("create folders");
    std::fs::write(level1.join("level2").join("deep.asc"), VALID_ASC).expect("write deep.asc");
    let mut visited = HashSet::new();
    let mut problems = Vec::new();
    Walk {
        recurse: true,
        max_depth: 1,
        visited: &mut visited,
        files: &mut out,
        notes: &mut notes,
        problems: &mut problems,
        stop: &stop,
    }
    .enter(&level1, 1);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("deeper"), "{problems:?}");
    assert!(out.is_empty(), "the deep file was not reached: {out:?}");

}

/// A tree nested deeper than the cap is imported as far as it reaches, and the summary says
/// the scan is incomplete and the import counts as having failures, through
/// `import_path`, for tests.
#[test]
fn a_tree_deeper_than_the_cap_gives_an_incomplete_summary_and_failures() {
    let root = temp_dir_for_test("scan_too_deep");
    std::fs::write(root.join("top.asc"), VALID_ASC).expect("write top.asc");
    let mut deepest = root.to_path_buf();
    for _ in 0..MAX_RECURSE_DEPTH + 2 {
        deepest.push("d");
    }
    std::fs::create_dir_all(&deepest).expect("create the deep tree");
    std::fs::write(deepest.join("deep.asc"), VALID_ASC).expect("write deep.asc");
    let db = open_temp_db(temp_db_path_for_test("scan_too_deep"));

    let outcome = import_path(&db, &root, true, |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    assert!(
        outcome.report.summary().contains("could not be read completely"),
        "{}",
        outcome.report.summary()
    );
    assert!(outcome.report.has_failures(), "{}", outcome.report.summary());

}

/// `Cut.ASC`, `Cut.gem` and `Cut.GCS` are one design in three formats. A folder import takes
/// the `.asc` once, and the summary names the two schedules that were left out.
#[test]
fn schedules_of_one_stem_collapse_to_the_winner_in_a_folder_import() {
    let dir = temp_dir_for_test("schedule_collapse");
    std::fs::write(dir.join("Cut.GCS"), "x").expect("write gcs");
    std::fs::write(dir.join("Cut.gem"), "x").expect("write gem");
    std::fs::write(dir.join("Cut.ASC"), VALID_ASC).expect("write asc");
    std::fs::write(dir.join("Cut.psdd"), design_text()).expect("write design");

    let scan = scan_import(&dir, false, &AtomicBool::new(false)).expect("scan");
    assert_eq!(names(&paths_of(scan.files)), ["Cut.ASC"]);
    assert_eq!(scan.notes.len(), 1, "{:?}", scan.notes);
    assert!(scan.notes[0].contains("Cut.gem") && scan.notes[0].contains("Cut.GCS"));

    let db = open_temp_db(temp_db_path_for_test("schedule_collapse"));
    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    assert!(outcome.report.summary().contains("Left out"), "{}", outcome.report.summary());
    assert!(outcome.report.summary().contains("Cut.gem"), "{}", outcome.report.summary());
    assert!(outcome.report.had_notes());

}

/// A `.psdd` beside a schedule that is not a design file is not used,
/// and the import says so in a line of its own (not as an incomplete scan) and counts as having
/// failures, instead of dropping it without a word.
#[test]
fn an_invalid_design_file_beside_a_schedule_is_reported() {
    let dir = temp_dir_for_test("invalid_sibling");
    std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write a.asc");
    std::fs::write(dir.join("a.psdd"), "this is not a design").expect("write a.psdd");
    let db = open_temp_db(temp_db_path_for_test("invalid_sibling"));

    let outcome = import_path(&db, &dir, false, |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    assert!(
        outcome
            .report
            .summary()
            .contains("1 design file is not valid and was not attached (a.psdd beside a.asc)"),
        "{}",
        outcome.report.summary()
    );
    assert!(
        !outcome.report.summary().contains("could not be read completely"),
        "an invalid file is not an unread place: {}",
        outcome.report.summary()
    );
    assert!(outcome.report.has_failures());
    let export = Page::open("docs/export.md");
    assert!(
        export
            .flat()
            .contains("A `.psdd` that is not a valid design file is not attached")
    );

}

/// A `.psdd` beside a schedule that cannot be read is reported too.
/// Skips where the file system still lets the test read it (a superuser, or no permission bits).
#[cfg(unix)]
#[test]
fn an_unreadable_design_file_beside_a_schedule_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir_for_test("unreadable_sibling");
    std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write a.asc");
    let design = dir.join("a.psdd");
    std::fs::write(&design, design_text()).expect("write a.psdd");
    std::fs::set_permissions(&design, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    if std::fs::read(&design).is_ok() {
        pleochroma_cut_test_support::skip::report(
            "an_unreadable_design_file_beside_a_schedule_is_reported",
            "the file stays readable",
        );
        return;
    }

    let db = open_temp_db(temp_db_path_for_test("unreadable_sibling"));
    let plan = plan_import(&db, &dir, false, &AtomicBool::new(false)).expect("plan");
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].name, "a.asc");
    assert_eq!(plan.problems.len(), 1, "{:?}", plan.problems);
    assert!(
        plan.problems[0].contains("could not be read"),
        "{:?}",
        plan.problems
    );

}

/// The import runs on the planned files. A file that arrives after
/// the plan was made (and the question asked) is not imported.
#[test]
fn a_file_added_after_the_plan_is_not_imported() {
    let dir = temp_dir_for_test("plan_added");
    std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write a.asc");
    let db = open_temp_db(temp_db_path_for_test("plan_added"));

    let plan = plan_import(&db, &dir, false, &AtomicBool::new(false)).expect("plan");
    std::fs::write(dir.join("b.asc"), VALID_ASC).expect("write b.asc later");
    let outcome = import_plan(&db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    assert!(
        conn.local_entry_id_for_file_name("b.asc")
            .expect("lookup")
            .is_none()
    );
    drop(conn);

}

/// A file changed after the plan is skipped and listed, not imported
/// under an approval that covered other content.
#[test]
fn a_file_changed_after_the_plan_is_skipped_and_listed() {
    let dir = temp_dir_for_test("plan_changed");
    std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write a.asc");
    let db = open_temp_db(temp_db_path_for_test("plan_changed"));

    let plan = plan_import(&db, &dir, false, &AtomicBool::new(false)).expect("plan");
    std::fs::write(dir.join("a.asc"), format!("{VALID_ASC}\n")).expect("rewrite a.asc");
    let outcome = import_plan(&db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert!(outcome.report.imported_ids().is_empty(), "{}", outcome.report.summary());
    assert!(outcome.report.summary().contains("changed"), "{}", outcome.report.summary());
    assert!(outcome.report.has_failures());

}

/// A name that began to collide after the question (no collision was
/// shown) is never written over; the catalogue keeps its row and the file is listed.
#[test]
fn a_name_that_began_to_collide_after_the_question_is_refused() {
    let dir = temp_dir_for_test("plan_late_collision");
    let other = temp_dir_for_test("plan_late_collision_other");
    std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write a.asc");
    std::fs::write(other.join("a.asc"), VALID_ASC).expect("write other a.asc");
    let db = open_temp_db(temp_db_path_for_test("plan_late_collision"));

    let plan = plan_import(&db, &dir, false, &AtomicBool::new(false)).expect("plan");
    assert_eq!(plan.collisions(), 0, "no question was needed");
    let seeded = import_path(&db, &other, false, |_| {});
    assert_eq!(seeded.report.imported_ids().len(), 1);

    let outcome = import_plan(&db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert!(outcome.report.imported_ids().is_empty(), "{}", outcome.report.summary());
    assert!(outcome.conflicts.is_some(), "the cutter is asked");
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(
        conn.local_family_for_file_name("a.asc")
            .expect("family")
            .len(),
        1
    );
    drop(conn);

}

/// The design file beside a schedule is digested with it. One that
/// changed after the plan skips the import and is listed; one that appeared after the plan
/// does the same; with it untouched the pair imports.
#[test]
fn a_design_file_changed_or_added_after_the_plan_skips_and_lists_the_import() {
    let dir = temp_dir_for_test("plan_companion");
    std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write a.asc");
    std::fs::write(dir.join("a.psdd"), design_text()).expect("write a.psdd");
    std::fs::write(dir.join("b.asc"), VALID_ASC).expect("write b.asc");
    let db = open_temp_db(temp_db_path_for_test("plan_companion"));

    let plan = plan_import(&db, &dir, false, &AtomicBool::new(false)).expect("plan");
    let planned = |name: &str| {
        plan.files
            .iter()
            .find(|file| file.name == name)
            .expect("planned")
    };
    assert!(
        planned("a.asc").companion.is_some(),
        "the design file is in the plan"
    );
    assert!(planned("b.asc").companion.is_none());

    std::fs::write(dir.join("a.psdd"), format!("{}\n", design_text())).expect("change a.psdd");
    std::fs::write(dir.join("b.psdd"), design_text()).expect("add b.psdd");
    let outcome = import_plan(&db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert!(outcome.report.imported_ids().is_empty(), "{}", outcome.report.summary());
    for name in ["a.asc", "b.asc"] {
        assert!(
            outcome.report.summary().contains(name),
            "{name}: {}",
            outcome.report.summary()
        );
    }
    assert!(
        outcome.report.summary().contains("design file"),
        "{}",
        outcome.report.summary()
    );
    assert!(outcome.report.has_failures());

}

/// Makes the file at `path` `length` bytes long without writing them.
fn set_length(path: &std::path::Path, length: u64) {
    std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .expect("open")
        .set_len(length)
        .expect("set the length");
}

#[test]
fn a_large_file_is_named_and_the_rest_is_imported() {
    let dir = temp_dir_for_test("large_files");
    std::fs::write(dir.join("good.asc"), VALID_ASC).expect("write good.asc");
    std::fs::write(dir.join("pair.asc"), VALID_ASC).expect("write pair.asc");
    set_length(&dir.join("big.gem"), 17 * 1024 * 1024);
    set_length(&dir.join("pair.psdd"), 96 * 1024 * 1024 + 1);
    let db = open_temp_db(temp_db_path_for_test("large_files"));
    let parsed =
        pleochroma_vault::local::import_asc("big.gem", VALID_ASC, None).expect("parses");
    db.lock()
        .expect("lock")
        .save_design_with_extras(
            &parsed.entry,
            &parsed.detail,
            &parsed.extras,
            pleochroma_vault::model::field_set::FieldSet::EMPTY,
            pleochroma_vault::local::LOCAL_SOURCE_ID,
        )
        .expect("saves");

    let never = AtomicBool::new(false);
    let plan = plan_import(&db, &dir, false, &never).expect("plan");
    assert_eq!(plan.collisions(), 0);
    let outcome = import_plan(&db, plan, PickReport::default(), &never, |_| {});

    let summary = outcome.report.summary();
    assert_eq!(outcome.report.imported_ids().len(), 2, "{summary}");
    assert!(outcome.report.has_failures(), "{summary}");
    for said in [
        "big.gem (17 MiB: too large to be a design file)",
        "pair.psdd beside pair.asc (97 MiB: too large to be a design file)",
    ] {
        assert!(summary.contains(said), "{said}: {summary}");
    }
    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let pair = conn
        .local_entry_id_for_file_name("pair.asc")
        .expect("lookup")
        .expect("imported");
    let row = conn
        .get_diagram_with_design_files(pair)
        .expect("reads")
        .expect("a row");
    drop(conn);
    let attached: Vec<&str> = row.attached_files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(attached, ["pair.asc"]);
}

#[test]
fn a_file_that_grew_over_the_limit_after_the_check_is_refused_as_changed() {
    let never = AtomicBool::new(false);
    for (folder, grown, length, said) in [
        (
            "grown_schedule",
            "a.asc",
            17 * 1024 * 1024,
            "a.asc (changed or removed after the check; import it again)",
        ),
        (
            "grown_design_file",
            "a.psdd",
            97 * 1024 * 1024,
            "its design file changed",
        ),
    ] {
        let dir = temp_dir_for_test(folder);
        std::fs::write(dir.join("a.asc"), VALID_ASC).expect("write a.asc");
        if grown == "a.psdd" {
            std::fs::write(dir.join(grown), design_text()).expect("write a.psdd");
        }
        let db = open_temp_db(temp_db_path_for_test(folder));
        let plan = plan_import(&db, &dir, false, &never).expect("plan");
        set_length(&dir.join(grown), length);

        let outcome = import_plan(&db, plan, PickReport::default(), &never, |_| {});

        let summary = outcome.report.summary();
        assert!(outcome.report.imported_ids().is_empty(), "{summary}");
        assert!(summary.contains(said), "{summary}");
    }
}

#[test]
fn a_raised_flag_stops_the_walk_before_the_next_folder() {
    let root = temp_dir_for_test("walk_stop");
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).expect("subfolder");
    std::fs::write(root.join("a.asc"), VALID_ASC).expect("write a.asc");
    std::fs::write(sub.join("b.asc"), VALID_ASC).expect("write b.asc");
    let walk = |up: bool, recurse: bool, max_depth: usize| {
        let stop = AtomicBool::new(up);
        let mut visited = HashSet::new();
        let (mut files, mut notes, mut problems) = (Vec::new(), Vec::new(), Vec::new());
        Walk {
            recurse,
            max_depth,
            visited: &mut visited,
            files: &mut files,
            notes: &mut notes,
            problems: &mut problems,
            stop: &stop,
        }
        .enter(&root, 0);
        (names(&paths_of(files)), problems, visited.len())
    };

    let (files, problems, entered) = walk(true, true, MAX_RECURSE_DEPTH);
    assert!(files.is_empty() && problems.is_empty(), "{files:?} {problems:?}");
    assert_eq!(entered, 0);
    let (files, problems, _) = walk(false, true, MAX_RECURSE_DEPTH);
    assert_eq!(files, ["a.asc", "b.asc"]);
    assert!(problems.is_empty(), "{problems:?}");
    let (files, problems, _) = walk(false, true, 0);
    assert_eq!(files, ["a.asc"]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("nested deeper than 0 folders"),
        "{problems:?}"
    );
    let (files, problems, _) = walk(false, false, MAX_RECURSE_DEPTH);
    assert_eq!(files, ["a.asc"]);
    assert!(problems.is_empty(), "{problems:?}");

}

#[test]
fn a_stopped_check_is_no_empty_folder() {
    let dir = temp_dir_for_test("plan_stop");
    let files: Vec<PathBuf> = ["a.asc", "b.asc", "c.asc"]
        .iter()
        .map(|name| {
            let path = dir.join(name);
            std::fs::write(&path, VALID_ASC).expect("write");
            path
        })
        .collect();
    let empty = temp_dir_for_test("plan_stop_empty");
    let db = open_temp_db(temp_db_path_for_test("plan_stop"));

    let up = AtomicBool::new(true);
    assert!(matches!(
        plan_import(&db, &dir, true, &up),
        Err(PlanRefusal::Stopped)
    ));

    let stop = AtomicBool::new(false);
    let mut handed = 0;
    let asked = std::iter::from_fn(|| {
        let next = files.get(handed).cloned();
        handed += 1;
        assert!(handed < 3, "the third path was asked for");
        if handed == 2 {
            stop.store(true, Ordering::SeqCst);
        }
        next
    });
    assert!(matches!(
        plan_files(
            &db,
            asked.map(|path| crate::gui::library::local::import::listing::ScannedFile {
                path,
                design_file: None,
            }),
            &stop
        ),
        Err(PlanRefusal::Stopped)
    ));

    let down = AtomicBool::new(false);
    let refused = plan_import(&db, &empty, true, &down);
    assert!(
        matches!(&refused, Err(PlanRefusal::Message(text)) if text.contains("files were found in")),
        "{refused:?}"
    );
    let plan = plan_import(&db, &dir, true, &down).expect("planned");
    assert_eq!(plan.files.len(), 3);

}
