//! Tests of the repeated names of a plan, their order and the time of a file.

use super::{super::listing::ScannedFile, *};
use crate::gui::library::local::helpers::test_support::{
    VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
};
use std::time::Duration;

/// A planned file whose digests are filled with `content` and `companion`.
fn planned(
    folder: &str,
    name: &str,
    content: Option<u8>,
    companion: Option<u8>,
    seconds: Option<u64>,
) -> PlannedFile {
    PlannedFile {
        companion: companion.map(|byte| Companion {
            name: "x.psdd".to_owned(),
            path: Path::new(folder).join("x.psdd"),
            content: [byte; 32],
        }),
        path: Path::new(folder).join(name),
        name: name.to_owned(),
        content: content.map_or(Checked::Unreadable, |byte| Checked::Content([byte; 32])),
        approved: Some(Vec::new()),
        modified: seconds.map(|at| SystemTime::UNIX_EPOCH + Duration::from_secs(at)),
    }
}

fn plan_of(files: Vec<PlannedFile>) -> ImportPlan {
    ImportPlan {
        origin: PathBuf::from("pick"),
        vault: None,
        files,
        problems: Vec::new(),
        notes: Vec::new(),
        invalid: Vec::new(),
    }
}

#[test]
fn only_names_with_different_content_are_repeated() {
    let a = |content, companion| planned("a", "r.asc", content, companion, None);
    let b = |content, companion| planned("b", "r.asc", content, companion, None);
    let one = |content| a(Some(content), None);
    let other = |content| b(Some(content), None);
    let rows: [(Vec<PlannedFile>, &[&str]); 8] = [
        (vec![one(1)], &[]),
        (vec![one(1), other(1)], &[]),
        (vec![one(1), other(2)], &["r.asc"]),
        (
            vec![one(1), planned("b", "R.ASC", Some(2), None, None)],
            &["r.asc"],
        ),
        (vec![a(Some(1), Some(5)), b(Some(1), Some(6))], &["r.asc"]),
        (vec![one(1), b(Some(1), Some(6))], &["r.asc"]),
        (vec![one(1), b(None, None)], &[]),
        (
            vec![
                one(1),
                other(2),
                planned("c", "r.asc", Some(3), None, None),
                planned("a", "s.gem", Some(1), None, None),
                planned("b", "s.gem", Some(2), None, None),
            ],
            &["r.asc", "s.gem"],
        ),
    ];
    for (number, (files, expected)) in rows.into_iter().enumerate() {
        assert_eq!(plan_of(files).repeated(), expected, "row {number}");
    }
}

/// The folder and time of each file, to compare orders by.
fn order(files: &[PlannedFile]) -> Vec<PathBuf> {
    files.iter().map(|file| file.path.clone()).collect()
}

#[test]
fn the_files_of_a_repeated_name_are_sorted_by_time_in_the_places_they_hold() {
    let file = |folder: &str, name: &str, content: u8, at: Option<u64>| {
        planned(folder, name, Some(content), None, at)
    };
    let sorted = |mut files: Vec<PlannedFile>, held: &dyn Fn(&PlannedFile) -> bool| {
        order_versions(&mut files, held);
        order(&files)
    };
    let none = |_: &PlannedFile| false;

    let x = file("x", "x.asc", 9, None);
    let y = file("y", "y.asc", 8, None);
    let late = file("late", "r.asc", 1, Some(30));
    let early = file("early", "r.asc", 2, Some(10));
    let untimed = file("untimed", "r.asc", 3, None);
    let files = vec![
        x.clone(),
        late.clone(),
        y.clone(),
        early.clone(),
        untimed.clone(),
    ];
    assert_eq!(
        sorted(files, &none),
        order(&[x.clone(), untimed, y.clone(), early, late])
    );

    let same = vec![
        file("a", "r.asc", 1, Some(10)),
        file("b", "r.asc", 2, Some(10)),
    ];
    assert_eq!(sorted(same.clone(), &none), order(&same));

    let lone = vec![x, y];
    let never = |_: &PlannedFile| -> bool { panic!("no repeated name") };
    assert_eq!(sorted(lone.clone(), &never), order(&lone));

    let is_late = |file: &PlannedFile| file.path.starts_with("late");
    let pair = |name: &str, companion: Option<u8>| {
        vec![
            planned("early", name, Some(1), companion, Some(10)),
            planned("late", name, Some(2), companion, Some(30)),
        ]
    };
    let schedules = pair("r.asc", None);
    let reversed = vec![schedules[1].clone(), schedules[0].clone()];
    assert_eq!(sorted(schedules, &is_late), order(&reversed));
    for design_files in [pair("r.psdd", None), pair("r.asc", Some(5))] {
        let expected = order(&design_files);
        assert_eq!(sorted(design_files, &is_late), expected);
    }
}

#[test]
fn the_plan_judges_the_design_file_by_its_first_bytes() {
    let dir = temp_dir_for_test("plan_verdicts");
    let db = open_temp_db(temp_db_path_for_test("plan_verdicts"));
    let schedule = dir.join("a.asc");
    std::fs::write(&schedule, VALID_ASC).expect("write");
    let design = dir.join("a.psdd");
    let text = "format = \"pleochroma-design\"\nversion = 1\n";
    std::fs::write(&design, text).expect("write");
    let other = dir.join("other");
    std::fs::create_dir(&other).expect("folder");
    let bad = other.join("a.psdd");
    std::fs::write(&bad, "this is not a design").expect("write");
    let plan_one = |design_file: Option<PathBuf>| {
        let scanned = ScannedFile {
            path: schedule.clone(),
            design_file,
        };
        planned_file(&db, scanned)
    };

    let (planned, verdict) = plan_one(Some(design));
    let companion = planned.companion.expect("attached");
    assert_eq!(companion.name, "a.psdd");
    assert_eq!(verdict, Verdict::Fine);
    let rows = [
        (Some(bad), Verdict::Invalid("a.psdd beside a.asc".to_owned())),
        (
            Some(dir.join("missing").join("a.psdd")),
            Verdict::Unread("design file 'a.psdd' beside 'a.asc' could not be read".to_owned()),
        ),
        (None, Verdict::Fine),
    ];
    for (design_file, expected) in rows {
        let (planned, verdict) = plan_one(design_file);
        assert!(planned.companion.is_none(), "{expected:?}");
        assert!(planned.content.digest().is_some(), "the schedule is planned");
        assert_eq!(verdict, expected);
    }
}

#[test]
fn a_schedule_that_is_missing_or_too_large_is_planned_without_content() {
    let dir = temp_dir_for_test("plan_no_content");
    let db = open_temp_db(temp_db_path_for_test("plan_no_content"));
    let large = dir.join("large.asc");
    std::fs::File::create(&large)
        .expect("create")
        .set_len(17 * 1024 * 1024)
        .expect("set the length");
    let plan_one = |path: PathBuf| {
        let scanned = ScannedFile {
            path,
            design_file: None,
        };
        planned_file(&db, scanned).0
    };

    let missing = plan_one(dir.join("missing.asc"));
    assert_eq!(missing.content, Checked::Unreadable);
    assert!(missing.approved.is_some(), "the name is looked up");

    let refused = plan_one(large);
    assert_eq!(
        refused.content,
        Checked::TooLarge {
            bytes: 17 * 1024 * 1024
        }
    );
    assert!(refused.approved.is_none(), "the name is not looked up");
    assert!(!refused.collides(), "no question");
}

#[test]
fn the_time_of_a_pair_is_that_of_its_design_file() {
    let dir = temp_dir_for_test("plan_times");
    let db = open_temp_db(temp_db_path_for_test("plan_times"));
    let at = |seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let write = |name: &str, text: &str, seconds: u64| {
        let path = dir.join(name);
        std::fs::write(&path, text).expect("write");
        std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open")
            .set_modified(at(seconds))
            .expect("set the time");
    };
    let design = pleochroma_cut_core::Design::new(
        pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
    );
    let text = pleochroma_cut_core::native::design_to_string(
        &design,
        None,
        &pleochroma_cut_core::native::DesignExtras::default(),
    )
    .expect("serializes");
    write("a.asc", VALID_ASC, 1_700_000_000);
    write("a.psdd", &text, 1_700_000_500);
    write("b.asc", VALID_ASC, 1_700_000_000);

    let plan = plan_import(&db, &dir, false, &std::sync::atomic::AtomicBool::new(false)).expect("plan");
    let found = |name: &str| {
        plan.files
            .iter()
            .find(|file| file.name == name)
            .cloned()
            .expect("planned")
    };
    assert_eq!(found("a.asc").modified, Some(at(1_700_000_500)));
    let b = found("b.asc");
    assert_eq!(b.modified, Some(at(1_700_000_000)));
    assert!(!held_by_library(&db, &b), "an empty library");

    let store = |contents: &str| {
        let parsed = local::import_asc("b.asc", contents, None).expect("parses");
        let guard = db.lock().expect("lock");
        guard
            .save_design_with_extras(
                &parsed.entry,
                &parsed.detail,
                &parsed.extras,
                pleochroma_vault::model::field_set::FieldSet::EMPTY,
                local::LOCAL_SOURCE_ID,
            )
            .expect("saves");
    };
    let replanned = || {
        let scanned = ScannedFile {
            path: dir.join("b.asc"),
            design_file: None,
        };
        planned_file(&db, scanned).0
    };
    store(VALID_ASC);
    let held = replanned();
    assert!(held_by_library(&db, &held), "the same bytes");
    store(&VALID_ASC.replace("-41.000000", "-42.000000"));
    assert!(!held_by_library(&db, &replanned()), "other bytes");
    let unasked = PlannedFile {
        approved: None,
        ..held.clone()
    };
    assert!(!held_by_library(&db, &unasked), "unknown rows");
    let unread = PlannedFile {
        content: Checked::Unreadable,
        ..held
    };
    assert!(!held_by_library(&db, &unread), "no content");
}
