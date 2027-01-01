//! What the cutter's answer covers: the catalogue rows as the question saw them and the
//! content of the schedule and design file.
//!
//! "The question is up" is the time between [`plan_import`] and [`import_plan`]: accepting the
//! dialog runs `import_plan` on exactly that plan. A second connection changes the library or
//! the files in between.

use super::{
    super::{
        approval::Approval,
        pipeline::{RunOutcome, import_path, import_plan, import_plan_observed},
        plan::{ImportPlan, plan_import},
        report::PickReport,
    },
    design_text, write_stamped,
};
use crate::gui::library::local::helpers::test_support::{
    OpenTestLibrary, TestFolder, VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
};
use pleochroma_vault::{db::sqlite::Database, model::metadata_update::MetadataUpdate};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{Duration, SystemTime},
};

/// The same design as [`VALID_ASC`] with another index list: a different design of the same
/// length.
fn other_asc() -> String {
    VALID_ASC.replace("84 76 68 60", "84 76 68 12")
}

/// [`VALID_ASC`] with another refractive index: a newer version of the same design.
fn edited_asc() -> String {
    VALID_ASC.replace("I 1.72", "I 1.74")
}

/// A catalogue holding `a.asc` and an unrelated `b.asc`, a folder to import `a.asc` from, and
/// a second connection to the catalogue.
struct Scene {
    db: OpenTestLibrary,
    other: OpenTestLibrary,
    id: i64,
    /// The id and revision of `b.asc`, which no import here may touch.
    unrelated: (i64, Option<i64>),
    _seed_dir: TestFolder,
    dir: TestFolder,
}

impl Scene {
    fn new(label: &str) -> Self {
        let seed_dir = temp_dir_for_test(&format!("{label}_seed"));
        let dir = temp_dir_for_test(label);
        std::fs::write(seed_dir.join("a.asc"), VALID_ASC).expect("write seed");
        std::fs::write(seed_dir.join("b.asc"), other_asc()).expect("write unrelated");
        std::fs::write(dir.join("a.asc"), edited_asc()).expect("write a.asc");
        let db = open_temp_db(temp_db_path_for_test(label));
        let seeded = import_path(&db, &seed_dir, false, |_| {});
        assert_eq!(seeded.report.imported_ids().len(), 2, "{}", seeded.report.summary());
        let other = db.open_another();
        let [a, b] = [seeded.report.imported_ids()[0], seeded.report.imported_ids()[1]];
        let unrelated = (b, revision_of(&db, b));
        Self {
            db,
            other,
            id: a,
            unrelated,
            _seed_dir: seed_dir,
            dir,
        }
    }

    /// Every row of the name `a.asc` as `(id, url, revision, designer)`.
    fn rows(&self) -> Vec<(i64, String, Option<i64>, Option<String>)> {
        let conn = self
            .db
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        conn.local_family_for_file_name("a.asc")
            .expect("family")
            .into_iter()
            .map(|id| {
                let full = conn
                    .get_diagram_full(id)
                    .expect("query")
                    .expect("the row exists");
                let revision = conn.entry_updated_at(id).expect("revision");
                (id, full.url, revision, full.designer_info)
            })
            .collect()
    }

    /// Imports `text` as `a.asc` from another folder over the second connection.
    fn import_elsewhere(&self, label: &str, text: &str) {
        let dir = temp_dir_for_test(label);
        std::fs::write(dir.join("a.asc"), text).expect("write");
        let outcome = import_path(&self.other, &dir, false, |_| {});
        assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    }

    /// Checks that the unrelated design is as seeded.
    fn check_unrelated(&self) {
        assert_eq!(
            revision_of(&self.db, self.unrelated.0),
            self.unrelated.1,
            "the unrelated design is untouched"
        );
    }
}

/// The revision stamp of row `id`.
fn revision_of(db: &Arc<Mutex<Database>>, id: i64) -> Option<i64> {
    db.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry_updated_at(id)
        .expect("revision")
}

/// Asserts that `outcome` wrote nothing and names `change`, and returns the plan it asks again
/// about.
fn refused(outcome: RunOutcome, change: &str) -> ImportPlan {
    assert!(outcome.report.imported_ids().is_empty(), "{}", outcome.report.summary());
    // A file that waits for an answer is in no list.
    assert!(!outcome.report.has_failures(), "{}", outcome.report.summary());
    let conflicts = outcome.conflicts.expect("the cutter is asked again");
    assert_eq!(conflicts.changes, [format!("a.asc: {change}")]);
    conflicts.plan
}

/// The confirmed row is edited while the question is up. The edit stays; a
/// fresh approval updates that row.
///
/// Fails when `Approval::covers` answers yes for any question that was asked: the first run
/// then updates the edited row.
#[test]
fn a_row_edited_after_the_question_is_not_written_until_approved_again() {
    let scene = Scene::new("approval_edit");
    let plan = plan_import(&scene.db, &scene.dir, false, &AtomicBool::new(false)).expect("plan");
    assert_eq!(plan.collisions(), 1, "the question is asked");
    {
        let conn = scene
            .other
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let full = conn
            .get_diagram_full(scene.id)
            .expect("query")
            .expect("row");
        let update = MetadataUpdate {
            designer_info: Some("Edited Elsewhere".to_string()),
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
        conn.update_diagram_metadata(scene.id, &update)
            .expect("edit");
    }
    let edited = scene.rows();

    let again = refused(import_plan(&scene.db, plan, PickReport::default(), &AtomicBool::new(false), |_| {}), "1 design edited");
    assert_eq!(scene.rows(), edited, "the edited row is untouched");

    let outcome = import_plan(&scene.db, again, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert_eq!(outcome.report.imported_ids(), vec![scene.id], "{}", outcome.report.summary());
    assert!(outcome.conflicts.is_none());
    let rows = scene.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].3.as_deref(), Some("Edited Elsewhere"));
    scene.check_unrelated();
}

/// An edit that does not move the revision stamp (a tag) is a change too.
///
/// Fails when the approval compares ids and revision stamps only: the tagged row is then
/// written without a fresh decision.
#[test]
fn a_tag_added_after_the_question_is_a_change() {
    let scene = Scene::new("approval_tag");
    let plan = plan_import(&scene.db, &scene.dir, false, &AtomicBool::new(false)).expect("plan");
    let before = revision_of(&scene.db, scene.id);
    {
        let conn = scene
            .other
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        conn.add_tag_to_entry(scene.id, "Competition").expect("tag");
    }
    assert_eq!(revision_of(&scene.db, scene.id), before, "the stamp stays");

    let again = refused(import_plan(&scene.db, plan, PickReport::default(), &AtomicBool::new(false), |_| {}), "1 design edited");
    let outcome = import_plan(&scene.db, again, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert_eq!(outcome.report.imported_ids(), vec![scene.id], "{}", outcome.report.summary());
    scene.check_unrelated();
}

/// The confirmed row is deleted and another design takes its name. Nothing
/// is written; a fresh approval leaves that design alone and stores the file beside it.
///
/// Fails when a question once asked covers whatever rows the name has at the write.
#[test]
fn a_row_replaced_after_the_question_is_not_written() {
    let scene = Scene::new("approval_replace");
    let plan = plan_import(&scene.db, &scene.dir, false, &AtomicBool::new(false)).expect("plan");
    {
        let conn = scene
            .other
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        conn.delete_diagram_entry(scene.id).expect("delete");
    }
    scene.import_elsewhere("approval_replace_other", &other_asc());
    let replaced = scene.rows();
    assert_eq!(replaced.len(), 1);
    assert_ne!(replaced[0].0, scene.id);

    let again = refused(
        import_plan(&scene.db, plan, PickReport::default(), &AtomicBool::new(false), |_| {}),
        "1 design added, 1 design removed",
    );
    assert_eq!(scene.rows(), replaced, "the new design is untouched");

    let outcome = import_plan(&scene.db, again, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
    let rows = scene.rows();
    assert_eq!(rows.len(), 2, "no extra row: {rows:?}");
    assert_eq!(rows[0], replaced[0]);
    assert_eq!(rows[1].1, "local://a (2).asc");
    scene.check_unrelated();
}

/// A numbered sibling of the name appears while the question is up. Nothing
/// is written; a fresh approval updates only the row of the file's own design.
///
/// Fails when a question once asked covers whatever rows the name has at the write.
#[test]
fn a_sibling_added_after_the_question_is_not_written_over() {
    let scene = Scene::new("approval_sibling");
    let plan = plan_import(&scene.db, &scene.dir, false, &AtomicBool::new(false)).expect("plan");
    scene.import_elsewhere("approval_sibling_other", &other_asc());
    let with_sibling = scene.rows();
    assert_eq!(with_sibling.len(), 2);

    let again = refused(import_plan(&scene.db, plan, PickReport::default(), &AtomicBool::new(false), |_| {}), "1 design added");
    assert_eq!(scene.rows(), with_sibling);

    let outcome = import_plan(&scene.db, again, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert_eq!(outcome.report.imported_ids(), vec![scene.id], "{}", outcome.report.summary());
    let rows = scene.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1], with_sibling[1], "the sibling is untouched");
    scene.check_unrelated();
}

/// The controls: an unchanged catalogue imports as approved, also two files
/// of one name in one import (the second meets the row the first one wrote).
#[test]
fn an_unchanged_catalogue_imports_as_approved() {
    let scene = Scene::new("approval_stable");
    let sub = scene.dir.join("sub");
    std::fs::create_dir_all(&sub).expect("subfolder");
    std::fs::write(sub.join("a.asc"), edited_asc()).expect("write sub/a.asc");
    let plan = plan_import(&scene.db, &scene.dir, true, &AtomicBool::new(false)).expect("plan");
    let outcome = import_plan(&scene.db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert_eq!(outcome.report.imported_ids(), vec![scene.id], "{}", outcome.report.summary());
    // The row that was unchanged in one file and written by another counts once, as imported.
    assert_eq!(
        outcome.report.unchanged_ids(),
        [] as [i64; 0],
        "{}",
        outcome.report.summary()
    );
    assert!(outcome.conflicts.is_none());
    assert_eq!(scene.rows().len(), 1);
    scene.check_unrelated();
}

/// An approval is bound to the catalogue it was asked about, and unreadable
/// rows are never covered.
#[test]
fn an_approval_does_not_carry_over_to_another_catalogue() {
    let scene = Scene::new("approval_vault");
    let plan = plan_import(&scene.db, &scene.dir, false, &AtomicBool::new(false)).expect("plan");
    let elsewhere = open_temp_db(temp_db_path_for_test("approval_vault_other"));
    let outcome = import_plan(&elsewhere, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert!(outcome.report.imported_ids().is_empty(), "{}", outcome.report.summary());
    assert!(
        outcome.report.summary().contains(
            "a.asc (save error: the library changed after the files were checked; import them \
             again)"
        ),
        "{}",
        outcome.report.summary()
    );

    let written = HashMap::new();
    let unread = Approval {
        vault: None,
        approved: None,
        written: &written,
    };
    assert!(!unread.covers(&[]));
    scene.check_unrelated();
}

/// Two schedules and two design files of equal length each, and a plan of the first pair.
struct Pair {
    db: OpenTestLibrary,
    dir: TestFolder,
    stamp: SystemTime,
    first: [String; 2],
    second: [String; 2],
}

impl Pair {
    fn new(label: &str) -> Self {
        let first = [VALID_ASC.to_string(), design_text(2.0)];
        let second = [other_asc(), design_text(2.5)];
        for (a, b) in first.iter().zip(&second) {
            assert_ne!(a, b);
            assert_eq!(a.len(), b.len(), "the swap keeps the length");
        }
        let dir = temp_dir_for_test(label);
        let db = open_temp_db(temp_db_path_for_test(label));
        let pair = Self {
            db,
            dir,
            stamp: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            first,
            second,
        };
        pair.write(&pair.first);
        pair
    }

    /// Writes `[schedule, design file]` with the pair's fixed modification time.
    fn write(&self, texts: &[String; 2]) {
        write_stamped(&self.dir.join("a.asc"), &texts[0], self.stamp);
        write_stamped(&self.dir.join("a.psdd"), &texts[1], self.stamp);
    }

    /// The stored `a.asc` and `a.psdd` of the only imported row.
    fn stored(&self, outcome: &RunOutcome) -> [String; 2] {
        assert_eq!(outcome.report.imported_ids().len(), 1, "{}", outcome.report.summary());
        let conn = self
            .db
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let full = conn
            .get_diagram_full(outcome.report.imported_ids()[0])
            .expect("query")
            .expect("row");
        drop(conn);
        ["a.asc", "a.psdd"].map(|name| {
            let file = full
                .attached_files
                .iter()
                .find(|file| file.name == name)
                .expect("attached");
            String::from_utf8(file.content.clone()).expect("text")
        })
    }

    /// Changes one file to its second version after the plan: nothing may be imported. Then
    /// the new pair, approved afresh, imports as it is.
    fn swap_is_refused(self, which: usize, reason: &str) {
        let plan = plan_import(&self.db, &self.dir, false, &AtomicBool::new(false)).expect("plan");
        let mut changed = self.first.clone();
        changed[which].clone_from(&self.second[which]);
        self.write(&changed);

        let outcome = import_plan(&self.db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
        assert!(outcome.report.imported_ids().is_empty(), "{}", outcome.report.summary());
        assert_eq!(
            outcome.report.summary(),
            format!(
                "No design was imported. 1 file was not imported (a.asc ({reason}; import it \
                 again))."
            )
        );
        assert!(outcome.report.has_failures());
        {
            let conn = self
                .db
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            assert_eq!(
                conn.local_family_for_file_name("a.asc").expect("family"),
                [] as [i64; 0]
            );
        }

        let fresh = plan_import(&self.db, &self.dir, false, &AtomicBool::new(false)).expect("plan again");
        let outcome = import_plan(&self.db, fresh, PickReport::default(), &AtomicBool::new(false), |_| {});
        assert_eq!(outcome.report.summary(), "Imported 1 design.");
        assert_eq!(self.stored(&outcome), changed);
    }
}

/// A schedule replaced by another of the same length and time is not
/// imported under the old approval.
///
/// Fails when the plan compares size and modification time only.
#[test]
fn a_schedule_swapped_with_the_same_size_and_time_is_refused() {
    Pair::new("swap_schedule").swap_is_refused(0, "changed or removed after the check");
}

/// The same for the design file beside it.
///
/// Fails when the companion is compared by size and modification time only.
#[test]
fn a_design_file_swapped_with_the_same_size_and_time_is_refused() {
    Pair::new("swap_design").swap_is_refused(
        1,
        "its design file changed, appeared, was removed or cannot be read after the check",
    );
}

/// A schedule that could not be read when it was checked is never imported,
/// also when it can be read by then. Skips where the permissions do not stop the read.
#[cfg(unix)]
#[test]
fn an_input_unreadable_at_the_check_is_reported_and_not_imported() {
    use std::os::unix::fs::PermissionsExt;
    let pair = Pair::new("unreadable_input");
    let schedule = pair.dir.join("a.asc");
    let mode = |bits| std::fs::set_permissions(&schedule, std::fs::Permissions::from_mode(bits));
    mode(0o000).expect("chmod");
    if std::fs::read(&schedule).is_ok() {
        pleochroma_cut_test_support::skip::report(
            "an_input_unreadable_at_the_check_is_reported_and_not_imported",
            "the file stays readable",
        );
        return;
    }
    let plan = plan_import(&pair.db, &pair.dir, false, &AtomicBool::new(false)).expect("plan");
    mode(0o644).expect("chmod back");
    let outcome = import_plan(&pair.db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
    assert!(outcome.report.imported_ids().is_empty(), "{}", outcome.report.summary());
    assert!(
        outcome
            .report.summary()
            .contains("could not be read when it was checked"),
        "{}",
        outcome.report.summary()
    );
}

/// Both files are replaced after they were read and checked. What was
/// approved is what gets parsed and stored.
///
/// Fails when a path is opened again after the check.
#[test]
fn files_replaced_after_the_check_import_the_approved_bytes() {
    let pair = Pair::new("swap_after_check");
    let plan = plan_import(&pair.db, &pair.dir, false, &AtomicBool::new(false)).expect("plan");
    let mut swapped = 0;
    let outcome = import_plan_observed(
        &pair.db,
        plan,
        PickReport::default(),
        &AtomicBool::new(false),
        |_| {},
        |_| {
            pair.write(&pair.second);
            swapped += 1;
        },
    );
    assert_eq!(swapped, 1, "the files changed between check and parse");
    assert_eq!(pair.stored(&outcome), pair.first);
}

/// A catalogue holding the designs of `seed` and a folder holding `files`, and a second
/// connection to tag rows with while a question is up.
struct Asked {
    db: OpenTestLibrary,
    other: OpenTestLibrary,
    dirs: [TestFolder; 2],
}

impl Asked {
    fn new(label: &str, seed: &[(&str, String)], files: &[(&str, String)]) -> Self {
        let seed_dir = temp_dir_for_test(&format!("{label}_seed"));
        let dir = temp_dir_for_test(label);
        for (folder, entries) in [(&seed_dir, seed), (&dir, files)] {
            for (name, text) in entries {
                std::fs::write(folder.join(name), text).expect("write");
            }
        }
        let db = open_temp_db(temp_db_path_for_test(label));
        import_path(&db, &seed_dir, false, |_| {});
        let other = db.open_another();
        Self {
            db,
            other,
            dirs: [seed_dir, dir],
        }
    }

    /// Plans the folder, tags the rows of `names` and runs the first import.
    fn first_run(&self, names: &[&str]) -> RunOutcome {
        let stop = AtomicBool::new(false);
        let plan = plan_import(&self.db, &self.dirs[1], false, &stop).expect("plan");
        let conn = self
            .other
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for name in names {
            let id = conn
                .local_entry_id_for_file_name(name)
                .expect("lookup")
                .expect("the row exists");
            conn.add_tag_to_entry(id, "Competition").expect("tag");
        }
        drop(conn);
        import_plan(&self.db, plan, PickReport::default(), &stop, |_| {})
    }
}

#[test]
fn a_follow_up_run_keeps_the_report_of_the_first() {
    let scene = Asked::new(
        "follow_up",
        &[("a.asc", VALID_ASC.to_string())],
        &[
            ("a.asc", edited_asc()),
            ("b.asc", other_asc()),
            ("bad.asc", "not an asc file".to_string()),
        ],
    );
    let first = scene.first_run(&["a.asc"]);
    let brought = first.report.imported_ids().to_vec();
    assert_eq!(brought.len(), 1);
    assert!(first.report.has_failures());
    let said = first.report.summary();
    assert!(
        said.contains("bad.asc") && !said.contains("a.asc"),
        "{said}"
    );
    let conflicts = first.conflicts.expect("asked again");
    assert_eq!(conflicts.changes, ["a.asc: 1 design edited"]);

    let stop = AtomicBool::new(false);
    let second = import_plan(&scene.db, conflicts.plan, first.report, &stop, |_| {});
    let ids = second.report.imported_ids();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], brought[0]);
    let said = second.report.summary();
    assert!(said.contains("Imported 2 designs."), "{said}");
    assert!(said.contains("bad.asc"), "{said}");
    assert!(second.conflicts.is_none());
}

#[test]
fn a_declined_file_is_named_with_its_reason() {
    let other = other_asc().replace("I 1.72", "I 1.74");
    for names in [&["a.asc"][..], &["a.asc", "b.asc"][..]] {
        let scene = Asked::new(
            "declined",
            &[("a.asc", VALID_ASC.to_string()), ("b.asc", other_asc())],
            &[("a.asc", edited_asc()), ("b.asc", other.clone())],
        );
        let mut first = scene.first_run(names);
        let conflicts = first.conflicts.take().expect("asked again");
        first.report.decline(&conflicts);
        assert!(first.report.has_failures());
        let said = first.report.summary();
        let places: Vec<usize> = names
            .iter()
            .map(|name| {
                let line =
                    format!("{name} (its designs in the library changed: 1 design edited)");
                assert_eq!(said.matches(&line).count(), 1, "{said}");
                said.find(&line).expect("named")
            })
            .collect();
        assert!(places.is_sorted(), "{said}");
    }
}

#[test]
fn an_unread_place_of_the_plan_is_told_once() {
    let scene = Asked::new(
        "told_once",
        &[("a.asc", VALID_ASC.to_string())],
        &[
            ("Cut.asc", other_asc()),
            ("Cut.gem", "x".to_string()),
            ("a.asc", edited_asc()),
            ("a.psdd", "this is not a design".to_string()),
        ],
    );
    let first = scene.first_run(&["a.asc"]);
    let conflicts = first.conflicts.expect("asked again");
    let stop = AtomicBool::new(false);
    let second = import_plan(&scene.db, conflicts.plan, first.report, &stop, |_| {});
    let said = second.report.summary();
    assert_eq!(said.matches("Cut.gem").count(), 1, "{said}");
    assert_eq!(said.matches("a.psdd").count(), 1, "{said}");
}

/// A file that is gone, or a design file that is gone, at the import is
/// reported and nothing of it is written.
#[test]
fn a_missing_input_is_reported_and_not_imported() {
    for (gone, reason) in [
        ("a.asc", "changed or removed after the check"),
        ("a.psdd", "its design file changed"),
    ] {
        let pair = Pair::new("missing_input");
        let plan = plan_import(&pair.db, &pair.dir, false, &AtomicBool::new(false)).expect("plan");
        std::fs::remove_file(pair.dir.join(gone)).expect("remove");
        let outcome = import_plan(&pair.db, plan, PickReport::default(), &AtomicBool::new(false), |_| {});
        assert!(outcome.report.imported_ids().is_empty(), "{}", outcome.report.summary());
        assert!(outcome.report.summary().contains(reason), "{}", outcome.report.summary());
        }
}
